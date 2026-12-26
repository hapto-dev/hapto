#!/usr/bin/env python3
"""Runs a lane's tests under Miri on every core, each test within a budget.

Miri interprets a program on one core, hundreds of times slower than the
machine runs it, so a test that takes a second in a debug build can take
minutes here. This splits a lane's tests into batches and runs one batch on
each core at a time. A test that takes longer than `BUDGET` is stopped and
fails the run by name, so a slow test shows the first time that the lane runs
it and can't use up the time of the others. The fix is a test that does less
work under Miri, not a larger budget (docs/testing.md, "Miri").

Undefined behaviour, or a call that the interpreter doesn't support, ends the
whole process. This reports that test as failed and goes on with the tests
that the process had left, so one run shows every failure. It also fails when
the process stops after its last test, as a thread that outlives its test can
make it do, and when a test that it listed didn't run.

NIGHTLY names the toolchain, `nightly` without it, and MIRIFLAGS adds flags to
the lane's own.

Usage: python3 scripts/run-miri.py host|core [--tree-borrows] [--jobs N]
"""

import argparse
import contextlib
import json
import os
import pathlib
import queue
import re
import signal
import subprocess
import sys
import threading
import time
import traceback

ROOT = pathlib.Path(__file__).resolve().parents[1]

# The longest that one test may take, in seconds.
BUDGET = 60
# The fewest tests that one process runs while more than that are left. Miri
# checks the whole test crate again each time that a process starts, which takes
# 10 to 20 seconds on GitHub's machines.
SMALLEST_BATCH = 20
# How many of the slowest tests the run lists at its end.
SLOWEST = 10

# Each lane's test binaries, as the arguments that select them. Miri can only
# find undefined behaviour where unsafe code runs, and the workspace's lints
# deny it but where a line allows it. So the lanes run the crates that allow
# it, and the hand-offs of hapto-learn and hapto-params, which rest on the
# unsafe code of `triple_buffer`.
LANES = {
    "host": [["-p", "hapto-host", "--features", "vst3,cabi,standalone,test-host", "--lib"]],
    "core": [
        ["-p", "hapto-params", "--lib"],
        *(["-p", "hapto-params", "--test", test] for test in ("large_values", "live", "live_stack")),
        *(["-p", "hapto-learn", "--test", test] for test in ("capture", "dispatch", "saved", "targets")),
    ],
}
# The crates that allow unsafe code and that no lane runs, each with why.
LEFT_OUT = {
    "hapto-midi-devices": "its unsafe code calls each system's MIDI, which Miri can't, so it builds without a backend",
    "hapto-standalone": "its unsafe code calls libpipewire and sets the signals' handlers",
    "hapto-webview": "its one unsafe block reads a macOS view",
}

ALLOWS_UNSAFE = re.compile(r"\b(?:allow|expect|warn)\(\s*(?:[\w:]+\s*,\s*)*unsafe_code\b")
DENIES_UNSAFE = re.compile(r"^\[lints\]\s*^workspace\s*=\s*true", re.MULTILINE)
PACKAGE = re.compile(r'^name\s*=\s*"([^"]+)"', re.MULTILINE)
LISTED = re.compile(r"^(\S+): test\r?$", re.MULTILINE)
# What libtest's process, and cargo's after it, returns when a test failed.
A_TEST_FAILED = 101


def crates_missed(root: pathlib.Path = ROOT) -> list[str]:
    """The crates that may hold unsafe code, and that neither a lane nor
    `LEFT_OUT` names. A crate may when its source, its tests or its build
    script allow it, or when its manifest doesn't take the workspace's lints,
    which deny it."""
    known = {suite[1] for suites in LANES.values() for suite in suites} | set(LEFT_OUT)
    missed = []
    manifests = [path for members in ("crates/*", "examples/*", "xtask") for path in root.glob(f"{members}/Cargo.toml")]
    for manifest in sorted(manifests):
        folders = [manifest.parent / name for name in ("src", "tests", "benches", "examples")]
        sources = [*manifest.parent.glob("*.rs"), *(path for folder in folders for path in folder.rglob("*.rs"))]
        text = manifest.read_text(encoding="utf-8")
        allows = any(ALLOWS_UNSAFE.search(path.read_text(encoding="utf-8")) for path in sources)
        if allows or not DENIES_UNSAFE.search(text):
            name = PACKAGE.search(text).group(1)
            if name not in known:
                missed.append(name)
    return missed


def batches(names: list[str], jobs: int) -> list[list[str]]:
    """`names` in batches for `jobs` processes at a time. The first ones are
    large, so that few processes start, and later ones are smaller, so that the
    last processes end at about the same time. Each batch takes its tests at
    even steps through those left, because slow tests are often in one
    module."""
    left, found = list(names), []
    while left:
        step = max(1, min(2 * jobs, len(left) // SMALLEST_BATCH))
        found.append(left[::step])
        del left[::step]
    return found


def stop(process: subprocess.Popen) -> None:
    """Stops `process` and what it started, since cargo runs the interpreter
    as a process of its own."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(process.pid)], capture_output=True, check=False)
    else:
        # It may have ended by itself.
        with contextlib.suppress(ProcessLookupError):
            os.killpg(process.pid, signal.SIGKILL)


class Results:
    """What each test did, printed as it ends, and the processes that run."""

    def __init__(self) -> None:
        self.lock = threading.Lock()
        self.times: dict[str, float] = {}
        self.ignored: set[str] = set()
        self.failed: dict[str, str] = {}
        self.running: set[subprocess.Popen] = set()
        self.stopped = False

    def ran(self, name: str, seconds: float) -> None:
        with self.lock:
            self.times[name] = seconds
            print(f"{seconds:6.1f} s  {name}", flush=True)

    def ignore(self, name: str) -> None:
        with self.lock:
            self.ignored.add(name)

    def fail(self, name: str, why: str, output: str = "") -> None:
        with self.lock:
            self.times.pop(name, None)
            self.failed[name] = why
            print(f"FAILED  {name}: {why}\n{output}", flush=True)

    def account_for(self, listed: list[str]) -> None:
        """Fails the run if a test of `listed` neither ended nor failed."""
        lost = [name for name in listed if name not in self.times.keys() | self.ignored | self.failed.keys()]
        if lost:
            self.fail(f"{len(lost)} of the {len(listed)} tests listed", "they didn't run", "\n".join(lost))

    def stop_all(self) -> None:
        """Stops every process, and lets no other start."""
        with self.lock:
            self.stopped = True
            for process in self.running:
                stop(process)


def event_of(line: str) -> dict | None:
    """The event that `line` holds in libtest's JSON, or `None` for a line that
    the interpreter, cargo or a test printed."""
    if not line.startswith("{"):
        return None
    try:
        event = json.loads(line)
    except json.JSONDecodeError:
        return None
    return event if "type" in event and "event" in event else None


def run_once(command: list[str], env: dict[str, str], label: str, results: Results, budget: float) -> set[str]:
    """Runs `command`, a test binary that prints libtest's JSON, and reports
    each of its tests. Returns the names of those that ended or were ended.

    `label` names the binary in what it prints."""
    with results.lock:
        if results.stopped:
            return set()
        process = subprocess.Popen(
            command, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True, encoding="utf-8", errors="replace", start_new_session=os.name != "nt",
        )
        results.running.add(process)
    done: set[str] = set()
    current, last, slow, since = None, None, None, 0.0
    output: list[str] = []
    timer = None
    expected = 0

    def out_of_time(name: str) -> None:
        nonlocal slow
        slow = name
        stop(process)

    for line in process.stdout:
        event = event_of(line)
        if event is None:
            output.append(line)
            continue
        if event["type"] != "test":
            continue
        name = event["name"]
        if event["event"] == "timeout":
            continue
        if timer:
            timer.cancel()
        if event["event"] == "started":
            current, since, output = name, time.monotonic(), []
            timer = threading.Timer(budget, out_of_time, [name])
            timer.start()
            continue
        done.add(name)
        current, last = None, name
        if event["event"] == "ok":
            results.ran(f"{label} {name}", time.monotonic() - since)
        elif event["event"] == "ignored":
            results.ignore(f"{label} {name}")
        else:
            expected = A_TEST_FAILED
            results.fail(f"{label} {name}", "the test failed", event.get("stdout", "") + "".join(output))
    process.stdout.close()
    process.wait()
    if timer:
        timer.cancel()
    with results.lock:
        results.running.discard(process)
        if results.stopped:
            return set()
    if slow:
        done.add(slow)
        why = f"stopped after {budget:g} seconds, so it needs to do less work under Miri"
        results.fail(f"{label} {slow}", why)
    elif current:
        done.add(current)
        results.fail(f"{label} {current}", "the interpreter stopped", "".join(output))
    elif not done:
        results.fail(label, f"no test ran (exit code {process.returncode})", "".join(output))
    elif process.returncode != expected:
        why = f"the interpreter stopped after this test's end (exit code {process.returncode})"
        results.fail(f"{label} {last}", why, "".join(output))
    return done


def run_batch(command: list[str], names: list[str], env: dict[str, str], label: str, results: Results, budget: float = BUDGET) -> None:
    """Runs the tests `names`, starting the binary again for those that are
    left each time a test ends it."""
    left = names
    while left:
        done = run_once([*command, *left], env, label, results, budget)
        if not done:
            return
        left = [name for name in left if name not in done]


def each(items: list, act, jobs: int, results: Results) -> None:
    """Calls `act` with each of `items`, `jobs` at a time. An exception from
    `act` fails the run, because the item's tests may not have run."""
    work: queue.Queue = queue.Queue()
    for item in items:
        work.put(item)

    def worker() -> None:
        while True:
            try:
                item = work.get_nowait()
            except queue.Empty:
                return
            try:
                act(item)
            except Exception as error:
                results.fail("run-miri.py", f"an error of its own, {error!r}", traceback.format_exc())

    # Daemons, and joined for a moment at a time, so that Ctrl+C reaches this
    # thread on Windows and ends the run.
    threads = [threading.Thread(target=worker, daemon=True) for _ in range(jobs)]
    for thread in threads:
        thread.start()
    try:
        for thread in threads:
            while thread.is_alive():
                thread.join(0.2)
    except KeyboardInterrupt:
        results.stop_all()
        raise


def main() -> int:
    parser = argparse.ArgumentParser(description="Runs a lane's tests under Miri on every core.")
    parser.add_argument("lane", choices=sorted(LANES))
    parser.add_argument("--tree-borrows", action="store_true", help="use Tree Borrows in place of Stacked Borrows")
    parser.add_argument("--jobs", type=int, default=os.cpu_count(), help="how many processes run at once")
    options = parser.parse_args()
    # A console or a file of Windows may not hold every character of a test's
    # output.
    sys.stdout.reconfigure(errors="backslashreplace")

    missed = crates_missed()
    if missed:
        print(f"these crates may hold unsafe code, and no lane runs them: {', '.join(missed)}", file=sys.stderr)
        return 1
    cargo = ["cargo", f"+{os.environ.get('NIGHTLY', 'nightly')}"]
    env = dict(os.environ)
    # Some tests leak an instance on purpose.
    flags = ["-Zmiri-ignore-leaks"]
    if options.tree_borrows:
        flags.append("-Zmiri-tree-borrows")
    if options.lane == "core":
        # The property tests read their folder and the clock.
        flags.append("-Zmiri-disable-isolation")
        env.setdefault("PROPTEST_CASES", "4")
    env["MIRIFLAGS"] = " ".join([*flags, env.get("MIRIFLAGS", "")]).strip()

    started = time.monotonic()
    subprocess.run([*cargo, "miri", "setup"], cwd=ROOT, env=env, check=True)
    results = Results()
    suites = LANES[options.lane]

    def command(suite: list[str]) -> list[str]:
        return [*cargo, "miri", "test", *suite, "--locked", "--"]

    def label(suite: list[str]) -> str:
        return " ".join(suite[1::2]) if "--test" in suite else suite[1]

    found = []
    listed: list[str] = []

    def list_tests(suite: list[str]) -> None:
        run = subprocess.run(
            [*command(suite), "--list", "--format", "terse"], cwd=ROOT, env=env,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace",
        )
        if run.returncode != 0:
            results.fail(label(suite), "its tests couldn't be listed", run.stdout + run.stderr)
            return
        names = LISTED.findall(run.stdout)
        if not names:
            results.fail(label(suite), "it lists no test", run.stdout + run.stderr)
        listed.extend(f"{label(suite)} {name}" for name in names)
        found.extend((suite, batch) for batch in batches(names, options.jobs))

    each(suites, list_tests, options.jobs, results)
    print(f"listed the tests of {len(suites)} binaries in {time.monotonic() - started:.0f} seconds", flush=True)

    def run_tests(item: tuple[list[str], list[str]]) -> None:
        suite, names = item
        json_output = ["-Zunstable-options", "--format", "json", "--exact"]
        run_batch([*command(suite), *json_output], names, env, label(suite), results)

    each(found, run_tests, options.jobs, results)
    results.account_for(listed)
    slowest = sorted(results.times.items(), key=lambda item: -item[1])[:SLOWEST]
    print(f"\nthe slowest, of at most {BUDGET} seconds each:")
    for name, seconds in slowest:
        print(f"{seconds:6.1f} s  {name}")
    print(
        f"{len(results.times)} tests passed, {len(results.ignored)} were ignored and {len(results.failed)} failed "
        f"in {time.monotonic() - started:.0f} seconds"
    )
    for name, why in results.failed.items():
        print(f"FAILED  {name}: {why}", file=sys.stderr)
    return 1 if results.failed or not results.times else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit("stopped")
