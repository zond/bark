"""The standing checks: faults no bench run may show, as functions of the boards' logs.

docs/bench-suite-2026-11-13.md, "The standing checks". Each check takes
parsed logs (`parse`) and returns findings: one of kind FAIL fails the run,
one of kind UNCHECKED says what the logs lack for the check to decide.
No dependencies beyond Python 3; tested by test_checks.py beside this file.

A log is what `bench.py capture` and the scenario runner write: each line
the board sent, after the host's clock in seconds when the host has one.
Every line the firmware logs starts `[ <uptime s> <LEVEL> ]`
(bark-fw/parts/src/usb_log.rs).
"""

from __future__ import annotations

import math
import re
from dataclasses import dataclass, field
from typing import Iterable

FAIL = "fail"
UNCHECKED = "unchecked"

# The uptime line's period: 20 half-periods of the LED's 500 ms blink
# (bark-fw/parts/src/power.rs, UPTIME_EVERY), logged while on USB, which
# every board on the bench is.
STATUS_PERIOD_S = 10.0
# A USB power event restarts the blink's half-period without counting it
# (parts/src/power.rs, `on_usb_only`), so a line may come up to one
# half-period late.
STATUS_SLACK_S = 0.5
# The longest a line waits in the board before the host can read it: the
# log's 4096-byte ring drained in 64-byte packets and the empty one that
# ends their transfer, one per 1 ms USB frame (bark-fw/parts/src/usb_log.rs,
# RING, PIECE and `Logger::drained`).
LOG_DRAIN_S = (4096 / 64 + 1) * 0.001

# The stack: what a node image must keep free beyond the most it has used,
# for what the disassembly cannot show (bark-fw/README.md, "Tasks and the
# stack"), and the least room any packed image leaves it
# (scripts/uf2.py, STACK_FLOOR).
STACK_MARGIN = 6 * 1024
STACK_FLOOR = 24 * 1024

# A heartbeat's listen-before-talk: three checks, each busy one followed
# by a random wait of up to 200 ms (spec "Heartbeat"; bark-proto Config,
# LBT_ATTEMPTS and LBT_BACKOFF_MAX): the first check is at most 400 ms
# before the skip.
LBT_SPAN_S = (3 - 1) * 0.200
# The error in mapping a board's uptime to the host's clock (`HostClock`):
# a calibrated RC oscillator's 250 ppm (nRF52840 Product Specification,
# LFRC) over the three status periods an estimate spans, and one USB frame.
CLOCK_SLACK_S = 3 * STATUS_PERIOD_S * 250e-6 + 0.001


# ---- the log -----------------------------------------------------------------

# The host's clock in front of a line (bench.py, `capture`).
HOST = re.compile(r"^(\d+\.\d+) (.*)$")
# The firmware's line header (parts/src/usb_log.rs); found anywhere, so that two
# records the host joined into one line are told apart.
HEADER = re.compile(r"\[\s*(\d+\.\d+)\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s*\]\s?")
# A survey build is a console (console/src/main.rs, `IMAGE`).
BANNER = re.compile(r"^bark-fw \S+ on .*?, (node|console|survey|quiet survey) image version (\d+), id=([0-9a-f]{12})")
BOOT_FACTS = re.compile(r"^boot: .*\bimage_version=(\d+)")
# Lines that are no record and no fault: the console's echo of what was
# typed, and a reader's notes of its own.
NOT_RECORDS = ("> ", "=== ", "--- ", "# ")


@dataclass
class Line:
    n: int  # the line's number in its file, 1 first
    host: float | None  # the host's clock when it read the line
    board: float  # the board's uptime when it logged it
    level: str
    text: str


@dataclass
class Boot:
    lines: list[Line] = field(default_factory=list)
    kind: str | None = None  # "node" or "console", from the banner
    version: int | None = None

    def first_host(self) -> float | None:
        return next((x.host for x in self.lines if x.host is not None), None)

    def last_host(self) -> float | None:
        return next((x.host for x in reversed(self.lines) if x.host is not None), None)


@dataclass
class Log:
    name: str
    boots: list[Boot] = field(default_factory=list)
    # Lines that are no whole record: (line number, what it held, why).
    broken: list[tuple[int, str, str]] = field(default_factory=list)

    @property
    def lines(self) -> list[Line]:
        return [x for b in self.boots for x in b.lines]

    @property
    def host_time(self) -> bool:
        return any(x.host is not None for b in self.boots for x in b.lines)


def parse(raw: Iterable[str], name: str) -> Log:
    """A board's log from its lines, split into boots.

    A boot starts at a banner, or where the uptime goes back: lines are
    logged in order, so within one boot it never does. A banner can be
    missed, since the boot logs before the host reopens the port
    (bark-fw/src/boot.rs). A line that holds two headers is two records
    whose join lost the end of the first; one with text before its header,
    or none, is a piece of a record whose start was lost, except the lines
    of an error's message (a panic's), which follow it."""
    log = Log(name)
    boot = Boot()
    log.boots.append(boot)
    continues = False
    for n, line in enumerate(raw, 1):
        line = line.rstrip("\r\n").replace("\r", "")
        h = HOST.match(line)
        host = float(h.group(1)) if h else None
        body = h.group(2) if h else line
        heads = list(HEADER.finditer(body))
        if not heads:
            # The reader opened the port in the middle of the first line.
            if n > 1 and body.strip() and not continues and not body.startswith(NOT_RECORDS):
                log.broken.append((n, body, "a line without its start"))
            continue
        lead = body[: heads[0].start()]
        if lead.strip() and not lead.startswith(NOT_RECORDS):
            log.broken.append((n, lead, "a line without its start"))
        if len(heads) > 1:
            log.broken.append((n, body, "two records on one line, the first cut"))
        for i, m in enumerate(heads):
            end = heads[i + 1].start() if i + 1 < len(heads) else len(body)
            x = Line(n, host, float(m.group(1)), m.group(2), body[m.end() : end].rstrip())
            banner = BANNER.match(x.text)
            prev = boot.lines[-1] if boot.lines else None
            if prev is not None and (banner or x.board < prev.board):
                boot = Boot()
                log.boots.append(boot)
            if banner:
                boot.kind = "node" if banner.group(1) == "node" else "console"
                boot.version = int(banner.group(2))
            facts = BOOT_FACTS.match(x.text)
            if facts and boot.version is None:
                boot.version = int(facts.group(1))
            boot.lines.append(x)
        continues = heads[-1].group(2) == "ERROR"
    if not log.boots[0].lines:
        log.boots.pop(0)
    return log


def read(path: str, name: str | None = None) -> Log:
    from pathlib import Path

    p = Path(path)
    with open(p, encoding="utf-8", errors="replace", newline="\n") as f:
        return parse(f, name or p.stem)


@dataclass
class Finding:
    check: str
    kind: str  # FAIL or UNCHECKED
    board: str
    what: str
    line: int | None = None  # the line's number in the board's log

    def __str__(self) -> str:
        at = f" line {self.line}" if self.line is not None else ""
        return f"{self.check}: {self.board}{at}: {self.what}"


# ---- the driver's 10 s line ----------------------------------------------------

# Its fields (bark-fw/src/node/report.rs, `Report::log_if_due`): the fixed ones,
# all integers but `update`, then the clock's and the battery's when known.
# test_checks.py holds this list to the format string in node/report.rs.
DRIVER_FIELDS = (
    "events frames failed failed_header failed_crc failed_timeout held radio_errors recoveries sniffs "
    "longest_handle_us longest_away_us empty_readies own_readies stuck_wakeups resets configured cold_starts tcxo_us "
    "tcxo_errors restarts restart_us restart_errors lost_move lost_check lost_tx lost_sniff stack_used unserved fixes fixes_no_cn0 "
    "pieces_taken update"
).split()
DRIVER_TAIL = "utc_s offset_min from battery_left_min drain_relay drain_sleepy".split()
NUMBER = re.compile(r"0|[1-9]\d*")
# The counters that count the radio's errors (bark-driver: `Stats` in
# lib.rs and sx1262.rs, `Delay` in tcxo.rs): a failed operation, the radio
# brought back after reading every channel busy, the chip reset after an
# error, and an oscillator start that set the error flag, cold or warm.
RADIO_COUNTERS = ("radio_errors", "recoveries", "resets", "tcxo_errors", "restart_errors")


def driver_fields(text: str) -> dict[str, str] | None:
    """The fields of a whole driver line; None for one the host cut and
    joined, whose fields are unknown, doubled, or not numbers. A log from
    an older build lacks some fields, which is no fault."""
    if not text.startswith("driver events="):
        return None
    out: dict[str, str] = {}
    key = None
    for token in text[len("driver ") :].split(" "):
        if "=" not in token and key == "update":
            # The update's phase holds a space: `holds:9 serving:0:0`.
            out[key] += " " + token
            continue
        key, eq, value = token.partition("=")
        if not eq or key in out or key not in DRIVER_FIELDS + DRIVER_TAIL:
            return None
        if key in DRIVER_FIELDS and key != "update" and not NUMBER.fullmatch(value):
            return None
        out[key] = value
    return out


# ---- the checks ----------------------------------------------------------------


def gaps(log: Log, end: float | None = None, silent_at_end: bool = False) -> list[Finding]:
    """A gap in the log: lines lost on the board or on the host.

    - a line broken by the host (`parse`), or a driver line it joined;
    - the firmware's own count of records it had no room for
      (`log: N records dropped`, parts/src/usb_log.rs);
    - two uptime lines of one boot further apart than the period allows;
    - two lines of one boot, or the last line and `end`, the run's end,
      further apart on the host's clock than the period and the log's
      drain allow: a board or a reader that stopped. Not at the end for a
      board the run left silent."""
    out = [Finding("gap", FAIL, log.name, why, n) for n, _, why in log.broken]
    longest = STATUS_PERIOD_S + STATUS_SLACK_S
    for boot in log.boots:
        last_up = None
        last_host = None
        for x in boot.lines:
            if x.text.startswith("driver events=") and driver_fields(x.text) is None:
                out.append(Finding("gap", FAIL, log.name, "a driver line cut and joined", x.n))
            m = re.match(r"log: (\d+) records dropped", x.text)
            if m:
                out.append(Finding("gap", FAIL, log.name, f"the board dropped {m.group(1)} records", x.n))
            if re.fullmatch(r"uptime \d+ s", x.text):
                if last_up is not None and x.board - last_up > longest:
                    out.append(
                        Finding("gap", FAIL, log.name, f"{x.board - last_up:.1f} s since the last uptime line", x.n)
                    )
                last_up = x.board
            if x.host is not None:
                if last_host is not None and x.host - last_host > longest + LOG_DRAIN_S:
                    out.append(
                        Finding("gap", FAIL, log.name, f"nothing read for {x.host - last_host:.1f} s", x.n)
                    )
                last_host = x.host
    if end is not None and not silent_at_end and log.boots:
        last = log.boots[-1].last_host()
        if last is not None and end - last > longest + LOG_DRAIN_S:
            out.append(Finding("gap", FAIL, log.name, f"silent for the last {end - last:.1f} s of the run"))
    return out


# What the firmware logs as it resets on purpose: every reboot it chooses
# goes through `update::reboot` (bark-fw/parts/src/update.rs), the
# console's `clock mark watchdog` hangs for the watchdog to reset the chip
# (console/src/clock_chip.rs, `mark`), and the host's 1200-baud touch goes
# through touch.rs.
REBOOT = re.compile(r"^reboot$")
HANG = re.compile(r"^clock mark: hanging until the watchdog resets the chip$")
TOUCH = re.compile(r"^touch: 1200 baud")
PANIC = re.compile(r"^previous boot (panicked|faulted)")
# How long after an action of the host that resets a board its next boot
# may come: the bootloader's copy and reset, and a swap of the loader's,
# about 50 s (bark-fw/README.md, "Updates"), with room.
RESET_AFTER_S = 120.0


# Another task may log between the firmware's `reboot` and the reset: a
# GPS fix line did, 6 ms after it (run of 2026-11-15).
REBOOT_LAG_S = 1.0


def said_reboot(boot: Boot) -> bool:
    """Whether the boot's last second holds the firmware's `reboot`, or
    its hang for the watchdog."""
    if not boot.lines:
        return False
    end = boot.lines[-1].board
    for x in reversed(boot.lines):
        if end - x.board > REBOOT_LAG_S:
            return False
        if REBOOT.match(x.text) or HANG.match(x.text):
            return True
    return False


def resets(log: Log, asked: list[float] | None = None) -> list[Finding]:
    """A reset the scenario did not ask for.

    Each boot after the log's first must follow the firmware's own
    `reboot`, or an action of the host that resets the board, in `asked`,
    its host times, within RESET_AFTER_S. Without `asked`, a log not
    written by the runner, the 1200-baud touch counts as asked. A panic
    or a fault is never asked for."""
    out = []
    for prev, boot in zip(log.boots, log.boots[1:]):
        first = boot.lines[0]
        panic = next((x for x in boot.lines if PANIC.match(x.text)), None)
        if panic is not None:
            out.append(Finding("reset", FAIL, log.name, panic.text, panic.n))
            continue
        tail = prev.lines[-1].text if prev.lines else ""
        if said_reboot(prev):
            continue
        t = boot.first_host()
        if asked is None:
            if TOUCH.match(tail):
                continue
        elif t is not None and any(0 <= t - a <= RESET_AFTER_S for a in asked):
            continue
        why = f"a reset after `{tail[:60]}`" if tail else "a reset"
        out.append(Finding("reset", FAIL, log.name, why, first.n))
    return out


# The core's trace as `{:?}` prints it: the ID in hex, then its top bits.
DROPPED = re.compile(r"^Dropped \{ msg_id: MsgId\(([0-9a-f]{8}):[0-9a-f]{4}\), reason: (\w+)")

# The reasons that lose nothing: a message given back is its application's
# again, with why (spec "Addresses"), and a return the parent answers seen
# is of a message the parent has (spec "Return to parent").
NOT_LOST = {"GivenBack", "ReturnSeen"}


def radio(log: Log) -> list[Finding]:
    """A radio error or a message dropped: a radio counter of the driver's
    line above zero in a boot (they count from the boot), a `radio:`
    warning, or the core's `Dropped` trace, but for a reason that loses
    nothing (`NOT_LOST`)."""
    out = []
    for boot in log.boots:
        worst: dict[str, tuple[int, int]] = {}
        for x in boot.lines:
            f = driver_fields(x.text)
            if f:
                for k in RADIO_COUNTERS:
                    v = int(f.get(k, "0"))
                    if v > worst.get(k, (0, 0))[0]:
                        worst[k] = (v, x.n)
            elif x.level == "WARN" and x.text.startswith("radio: "):
                out.append(Finding("radio", FAIL, log.name, x.text, x.n))
            m = DROPPED.match(x.text)
            if m and m.group(2) not in NOT_LOST:
                out.append(Finding("radio", FAIL, log.name, f"message {m.group(1)} dropped, {m.group(2)}", x.n))
        for k, (v, n) in worst.items():
            out.append(Finding("radio", FAIL, log.name, f"{k}={v}", n))
    return out


def core(log: Log) -> list[Finding]:
    """A wakeup the core still asked for once it had handled it: the
    driver's `stuck_wakeups` above zero in a boot (it counts from the
    boot), at the first line that shows it (`docs/core-interface.md`,
    "Time")."""
    out = []
    for boot in log.boots:
        for x in boot.lines:
            f = driver_fields(x.text)
            if f and int(f.get("stuck_wakeups", "0")) > 0:
                out.append(Finding("core", FAIL, log.name, f"stuck_wakeups={f['stuck_wakeups']}", x.n))
                break
    return out


def stack(log: Log, room: int | None = None) -> list[Finding]:
    """The stack's free room below its margin: the stack's room, from the
    board's image (`room`, scripts/uf2.py's `check_stack`) or else the
    floor every packed image leaves, less the most a node boot used
    (`stack_used`, bark-fw/src/stack.rs)."""
    room = STACK_FLOOR if room is None else room
    out = []
    for boot in log.boots:
        used = [(int(f["stack_used"]), x.n) for x in boot.lines if (f := driver_fields(x.text)) and "stack_used" in f]
        if not used:
            continue
        most, n = max(used)
        if room - most < STACK_MARGIN:
            out.append(
                Finding(
                    "stack", FAIL, log.name, f"{most} B used of {room} B: {room - most} B free, under {STACK_MARGIN}", n
                )
            )
    return out


# ---- across boards -------------------------------------------------------------


class HostClock:
    """A boot's uptime on the host's clock. A line reaches the host after
    the board logs it, never before, so the least of `host - board` over
    nearby lines is the offset; nearby, within a status period either
    side, keeps the oscillator's drift out (CLOCK_SLACK_S)."""

    def __init__(self, boot: Boot):
        self.least: dict[int, float] = {}
        for x in boot.lines:
            if x.host is not None:
                k = int(x.board // STATUS_PERIOD_S)
                d = x.host - x.board
                self.least[k] = min(d, self.least.get(k, d))

    def __bool__(self) -> bool:
        return bool(self.least)

    def host(self, board: float) -> float | None:
        k = int(board // STATUS_PERIOD_S)
        near = [self.least[j] for j in (k - 1, k, k + 1) if j in self.least]
        if not near:
            near = [self.least[min(self.least, key=lambda j: abs(j - k))]]
        return board + min(near)


# The core's trace of a heartbeat skipped for a busy channel, in its slot
# or not (bark-proto event.rs, `Trace::HeartbeatSkipped`): a burst's waits
# on a busy channel as a slot's does. A slot heartbeat skipped for another
# cause says nothing of the channel.
SKIPPED = re.compile(r"^HeartbeatSkipped \{ channel: Channel\((\d+)\), slot: (?:true|false), cause: Busy \}")
# A bench build's line as each transmission ends, its channel and its
# airtime (bark-fw/src/bench.rs, `Logged`).
TX = re.compile(r"^tx ch=(\d+) airtime_us=(\d+)$")


def transmissions(log: Log) -> list[tuple[float, float, int]]:
    """Every transmission of the log as (start, end, channel), on the
    host's clock."""
    out = []
    for boot in log.boots:
        clock = HostClock(boot)
        if not clock:
            continue
        for x in boot.lines:
            m = TX.match(x.text)
            if m:
                t = clock.host(x.board)
                out.append((t - int(m.group(2)) / 1e6, t, int(m.group(1))))
    return out


# A bench build's line for a listen-before-talk's check, its channel and
# what it read; 0 dBm where it got no reading, and a second line says so
# (bark-fw/src/bench.rs, `Logged`).
LBT = re.compile(r"^lbt ch=(\d+) preamble=\w+ dbm=(-?\d+)$")
NO_READING = re.compile(r"^bench: no reading ch=(\d+) ")


def heard(boot: Boot, skip: Line, ch: int) -> bool:
    """Whether every check the board logged for this skip read the
    channel: the skip is then noise the board measured, on a desk beside
    laptops, not a check that failed."""
    lo = skip.board - LBT_SPAN_S - CLOCK_SLACK_S
    read = 0
    for x in boot.lines:
        if not lo <= x.board <= skip.board:
            continue
        m = NO_READING.match(x.text)
        if m and int(m.group(1)) == ch:
            return False
        m = LBT.match(x.text)
        if m and int(m.group(1)) == ch:
            if int(m.group(2)) == 0:
                return False
            read += 1
    return read > 0


def heartbeats(logs: list[Log]) -> list[Finding]:
    """A heartbeat skipped for a busy channel that nothing explains: no
    transmission of another board on that channel overlaps the skip's
    checks, the LBT_SPAN_S before it, and the board's own checks did not
    all read the channel.

    Needs every board's transmissions (TX, a bench build's line) and the
    host's clock."""
    skips = [(log, x, boot) for log in logs for boot in log.boots for x in boot.lines if SKIPPED.match(x.text)]
    if not skips:
        return []
    if not any(TX.match(x.text) for log in logs for x in log.lines):
        return [Finding("heartbeat", UNCHECKED, "all", f"{len(skips)} skips, and no board logs its transmissions")]
    if not all(log.host_time for log in logs):
        return [Finding("heartbeat", UNCHECKED, "all", "a log without the host's clock")]
    sent = {log.name: transmissions(log) for log in logs}
    out = []
    clocks: dict[int, HostClock] = {}
    for log, x, boot in skips:
        clock = clocks.setdefault(id(boot), HostClock(boot))
        t = clock.host(x.board)
        ch = int(SKIPPED.match(x.text).group(1))
        lo, hi = t - LBT_SPAN_S - CLOCK_SLACK_S, t + CLOCK_SLACK_S
        busy = any(c == ch and s < hi and e > lo for name, txs in sent.items() if name != log.name for s, e, c in txs)
        if not busy and not heard(boot, x, ch):
            out.append(Finding("heartbeat", FAIL, log.name, f"skipped on channel {ch}, which no other board sent on and its checks did not read", x.n))
    return out


# ---- a relay's slots across a reboot -------------------------------------------------

# The core's trace of a relay's slot heartbeat (bark-proto event.rs,
# `Trace::SlotHeartbeat`): the slot's channel and its instant on the
# core's clock, which counts from the boot less a fixed epoch, the same in
# every image (bark-fw/src/clock.rs), so that it cancels in a difference.
SLOT = re.compile(r"^SlotHeartbeat \{ channel: Channel\((\d+)\), slot: Instant\((\d+)\),")
# A slot's channel steps on by one each interval (bark-proto radio.rs,
# CHANNELS; spec "Heartbeat").
CHANNELS = 13


def slot_kept(prev: Boot, boot: Boot) -> tuple[float, int, int] | None:
    """How a relay's first slot heartbeat in `boot` falls against the
    schedule of its last in `prev`, stepped on by whole intervals and a
    channel each: (seconds off it, its channel, the schedule's channel),
    on the host's clock. The interval is the least step between two slots
    of `prev`. None where `prev` has no two slots, `boot` none, or either
    no host's clock."""
    old = [(x, m) for x in prev.lines if (m := SLOT.match(x.text))]
    new = next(((x, m) for x in boot.lines if (m := SLOT.match(x.text))), None)
    steps = [int(b.group(2)) - int(a.group(2)) for (_, a), (_, b) in zip(old, old[1:])]
    steps = [s for s in steps if s > 0]
    a, b = HostClock(prev), HostClock(boot)
    if not steps or new is None or not a or not b:
        return None

    def at(clock: HostClock, x: Line, m: re.Match) -> float:
        return int(m.group(2)) / 1e6 + clock.host(x.board) - x.board

    interval = min(steps) / 1e6
    (x0, m0), (x1, m1) = old[-1], new
    gone = at(b, x1, m1) - at(a, x0, m0)
    k = round(gone / interval)
    return gone - k * interval, int(m1.group(1)), (int(m0.group(1)) + k) % CHANNELS


# ---- a sleepy node's watch of its anchor -------------------------------------------

# The core's trace of each window in which a sleepy node woke for its
# anchor's heartbeat, and of each listen for the anchor
# (bark-proto event.rs, `Trace::AnchorWatch`, `Trace::AnchorListen`).
WATCH = re.compile(r"^AnchorWatch \{ heard: (true|false), offset_us: (-?\d+),")
LISTEN = re.compile(r"^AnchorListen \{")
# A listening receiver loses about one heartbeat in ten
# (spec "Channel at boot", roadmap D47); a node whose clock keeps within
# the core's bound loses no more, since its window covers the heartbeat's
# every arrival.
WATCH_LOSS = 0.1
# How unlikely a count of catches must be, for a node that loses one in
# ten, before it fails: one run in a thousand.
WATCH_TAIL = 1e-3


def below(heard: int, n: int, p: float) -> float:
    """The chance of `heard` or fewer of `n`, each caught with chance `p`."""
    if heard >= n:
        return 1.0
    total = 0.0
    for k in range(heard + 1):
        total += math.exp(math.lgamma(n + 1) - math.lgamma(k + 1) - math.lgamma(n - k + 1)
                          + k * math.log(p) + (n - k) * math.log1p(-p))
    return min(total, 1.0)


def anchor(log: Log) -> list[Finding]:
    """A sleepy node that misses its anchor's watched heartbeat more often
    than a listening receiver loses one: fewer caught than a node losing
    WATCH_LOSS would catch but once in 1/WATCH_TAIL runs. What a node
    whose clock or window is wrong does, and why it then listens long:
    each miss in a row widens its watch, to a rotation's listen."""
    watches = [(x, WATCH.match(x.text)) for x in log.lines]
    watches = [(x, m) for x, m in watches if m]
    if not watches:
        return []
    heard = sum(m.group(1) == "true" for _, m in watches)
    begun = sum(1 for x in log.lines if LISTEN.match(x.text))
    n = len(watches)
    if below(heard, n, 1 - WATCH_LOSS) >= WATCH_TAIL:
        return []
    what = (f"caught {heard} of {n} of its anchor's heartbeats it woke for, where one lost in "
            f"{round(1 / WATCH_LOSS)} is expected; {begun} listens for the anchor")
    return [Finding("anchor", FAIL, log.name, what, watches[-1][0].n)]


# ---- each board's clock --------------------------------------------------------

# The core's bound on a node's clock against a rate all nodes share, so
# that two part by up to twice it (bark-proto relay/anchor.rs,
# CLOCK_DRIFT_PPM); test_checks.py holds it to the source.
CLOCK_PPM = 100
# The shortest boot whose rate is judged: a line may wait the log's drain
# and a USB frame before the host reads it, which at either end of an hour
# moves the rate by under 10 ppm.
RATE_SPAN_S = 3600.0
# The lines whose least delay stands for each end of a boot: a minute's.
RATE_END_S = 60.0
# Beyond any clock a board can have, even the RC oscillator uncalibrated
# (±2 %, nRF52840 Product Specification, LFRC): lines the host read
# long after the board logged them, a capture that was not live.
RATE_IMPOSSIBLE_PPM = 50_000
# The 32.768 kHz clock as the boot's facts give it (`src/boot.rs`), or as
# older firmware logged it on a line of its own.
LFCLK = re.compile(r"^(?:boot: lfclk=(.*?) display=|lfclk: (.*)$)")


@dataclass
class Rate:
    boot: Boot
    ppm: float  # the board's clock against the host's, fast if above 0
    span_s: float  # the board's uptime between the two ends
    bound_ppm: float  # the most the lines' delays can move it by
    lfclk: str | None  # what the boot logged of its 32.768 kHz clock


def rates(log: Log) -> list[Rate]:
    """Each boot's clock rate against the host's, for boots of at least
    RATE_SPAN_S with the host's clock. A line reaches the host after the
    board logs it, never before, so at each end the least `host - board`
    of a minute's lines is the offset; the rate is how the offset moves."""
    out = []
    for boot in log.boots:
        timed = [x for x in boot.lines if x.host is not None]
        if not timed or timed[-1].board - timed[0].board < RATE_SPAN_S:
            continue
        first = [x for x in timed if x.board - timed[0].board <= RATE_END_S]
        last = [x for x in timed if timed[-1].board - x.board <= RATE_END_S]
        a = min(first, key=lambda x: x.host - x.board)
        b = min(last, key=lambda x: x.host - x.board)
        span = b.board - a.board
        if b.host - a.host < RATE_SPAN_S:
            continue
        ppm = (span - (b.host - a.host)) / (b.host - a.host) * 1e6
        if abs(ppm) > RATE_IMPOSSIBLE_PPM:
            continue
        bound = 2 * (LOG_DRAIN_S + 0.001) / span * 1e6
        lf = next((m.group(1) or m.group(2) for x in boot.lines if (m := LFCLK.match(x.text))), None)
        out.append(Rate(boot, ppm, span, bound, lf))
    return out


def clocks(logs: list[Log]) -> list[Finding]:
    """Each pair of boards whose clocks surely part by more than the core
    allows two nodes' (2 × CLOCK_PPM), both rates measured against the
    host's clock, whose own rate cancels in the difference. A board's
    offset from true time, which boards built alike share, is no fault."""
    each = [(log, r) for log in logs for r in rates(log)]
    out = []
    for i, (la, a) in enumerate(each):
        for lb, b in each[i + 1:]:
            if la.name == lb.name or abs(a.ppm - b.ppm) - a.bound_ppm - b.bound_ppm <= 2 * CLOCK_PPM:
                continue
            for (l, r), o in (((la, a), b), ((lb, b), a)):
                on = f", {r.lfclk}" if r.lfclk else ""
                what = (f"{r.ppm:+.0f} ppm against the host, {abs(r.ppm - o.ppm):.0f} from a board"
                        f" at {o.ppm:+.0f}, beyond {2 * CLOCK_PPM}{on}")
                out.append(Finding("clock", FAIL, l.name, what, r.boot.lines[0].n))
    return out


def rate_lines(logs: list[Log], labels: dict[str, str] | None = None) -> list[str]:
    """A report line for each board's clock in each long boot, the board
    by its label in `labels` where it has one."""
    out = []
    for log in logs:
        name = (labels or {}).get(log.name, log.name)
        for r in rates(log):
            on = f", {r.lfclk}" if r.lfclk else ""
            out.append(f"clock {name}: {r.ppm:+.0f} ppm ±{r.bound_ppm:.0f} over {r.span_s / 3600:.1f} h"
                       f" from line {r.boot.lines[0].n}{on}")
    return out


POLLS = re.compile(r"^bench: longest poll task=(\w+) .* polls=(\d+)(?: busy_us=(\d+))?$")

# A task's polls in a second, at most: a choice. Each poll follows an
# event, an interrupt or a timer. The busiest task seen, the USB's while
# the log went out, was polled 73 times a second, and two tasks that woke
# each other without end 76 000 (2026-11-26): this lies well between.
POLLS_A_SECOND = 1000
# The line comes once a minute (bark-fw/README.md, "Bench build").
POLLS_LINE_S = 60
# A task's mean time a poll, less the interrupts, under which polls past
# the limit are a task woken without end rather than work done a step a
# poll. The two tasks that woke each other 76 000 times a second had at
# most 13 us a poll; a block of an update decoded from none of its data
# pieces, some 135 000 steps of 16 bytes read or summed, took 108 and
# 111 us a poll on two boards (2026-12-02).
POLL_WORK_US = 13


def polls(log: Log) -> list[Finding]:
    """A task polled without end, which keeps the processor from
    sleeping: more polls in a minute's line than events can ask for, each
    too short to be a step of work. A line without the polls' time is
    judged by their count alone. Once for each task of a boot, at its
    first such line."""
    out = []
    for boot in log.boots:
        seen = set()
        for x in boot.lines:
            m = POLLS.match(x.text)
            if not m or m.group(1) in seen:
                continue
            task, count, busy = m.group(1), int(m.group(2)), m.group(3)
            if count <= POLLS_A_SECOND * POLLS_LINE_S:
                continue
            if busy is not None and int(busy) >= POLL_WORK_US * count:
                continue
            seen.add(task)
            what = f"task {task} polled {count} times in a minute"
            if busy is not None:
                what += f", {int(busy) / count:.1f} us a poll"
            out.append(Finding("polls", FAIL, log.name, what, x.n))
    return out


def standing(
    logs: list[Log],
    asked: dict[str, list[float]] | None = None,
    rooms: dict[str, int] | None = None,
    end: float | None = None,
    silent_at_end: set[str] | frozenset[str] = frozenset(),
) -> list[Finding]:
    """Every standing check over the logs of one run. `asked`: each
    board's resetting actions, host times; `rooms`: each board's stack room;
    `end`: the run's end on the host's clock; `silent_at_end`: the boards
    the run left in their bootloader."""
    out = []
    for log in logs:
        out += resets(log, None if asked is None else asked.get(log.name, []))
        out += radio(log)
        out += core(log)
        out += stack(log, (rooms or {}).get(log.name))
        out += polls(log)
        out += gaps(log, end, log.name in silent_at_end)
        out += anchor(log)
    out += heartbeats(logs)
    out += clocks(logs)
    return out


def summary(findings: list[Finding], each: int = 5) -> list[str]:
    """The findings by check and board, the first few of each in full."""
    groups: dict[tuple[str, str, str], list[Finding]] = {}
    for f in findings:
        groups.setdefault((f.check, f.board, f.kind), []).append(f)
    out = []
    for (check, board, kind), fs in groups.items():
        word = "FAIL" if kind == FAIL else "unchecked"
        out.append(f"{word} {check} {board}: {len(fs)}")
        out += [f"    {f}" for f in fs[:each]]
        if len(fs) > each:
            out.append(f"    ... {len(fs) - each} more")
    return out
