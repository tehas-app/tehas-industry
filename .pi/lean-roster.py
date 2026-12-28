#!/usr/bin/env python3
"""Runs every test of the workspace in a checkout and writes a JUnit report of
them, for pi-rukas's lean driver (.pi/work.json verify.roster). Lean runs it at
a run's head, and at its base when a test failed there, and compares the names.

  python3 -I .pi/lean-roster.py <checkout> <report>

A test is named by its package, its target and its path in the program, the
same in any checkout. An ignored test is left out: lean would read it as one
that passed. Two names stand for no test, and hold parentheses, which no
Rust path does: `(build)`, that the workspace's tests build, and `(run)`, that
one test program reached its end. A change that breaks either is then a test
that newly fails.

Exit: 0 every test passed, 1 one failed, 2 the results could not be read and
no report was written, 64 usage.
"""

import json
import os
import re
import subprocess
import sys
from collections.abc import Iterable, Sequence
from xml.sax.saxutils import quoteattr

RUNNING = re.compile(r"^\s+Running .*\((.+)\)$")
# A verdict can follow, on its line, what a program that a test started printed
# with no newline. RESULT's counts tell a line that only looks like a verdict.
CASE = re.compile(r"^.*?test (\S+)(?: - should panic(?: with .*)?)? \.\.\. (ok|FAILED|ignored)\b")
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed;")

# Whether each test, by its program and its name, passed.
Verdicts = dict[tuple[str, str], bool]


class Unread(Exception):
    """The run's output does not add up."""


def artifact(line: str) -> tuple[str, str] | None:
    """The program and its name, when cargo says on `line` that it built a test."""
    try:
        said = json.loads(line)
    except ValueError:
        return None
    if said.get("reason") != "compiler-artifact" or not said.get("executable"):
        return None
    if not said["profile"]["test"]:
        return None
    package = os.path.basename(os.path.dirname(said["manifest_path"]))
    target = said["target"]
    return said["executable"], f"{package}::{target['kind'][0]}::{target['name']}"


def read(lines: Iterable[str], root: str) -> Verdicts:
    """The verdicts of a run, {(program, test): passed}, from cargo's output."""
    names: dict[str, str] = {}
    out: Verdicts = {}
    seen: set[str] = set()
    built = False
    program: str | None = None
    results, counts = False, [0, 0]
    for line in lines:
        line = line.rstrip("\n")
        if line.startswith("{"):
            if found := artifact(line):
                names[found[0]] = found[1]
            elif line.startswith('{"reason":"build-finished"'):
                built = json.loads(line)["success"]
        elif started := RUNNING.match(line):
            path = os.path.join(root, started[1])
            if path not in names:
                raise Unread(f"cargo ran a program it did not name: {path}")
            program, results, counts = names[path], True, [0, 0]
            seen.add(program)
            out[program, "(run)"] = False
        elif program is None:
            continue
        elif ended := RESULT.match(line):
            if counts != [int(ended[1]), int(ended[2])]:
                raise Unread(f"{program}: {line}, and {counts} were read")
            out[program, "(run)"] = True
            program = None
        elif line in ("failures:", "successes:"):
            # What a test printed follows, and may look like a verdict.
            results = False
        elif results and (case := CASE.match(line)) and case[2] != "ignored":
            passed = case[2] == "ok"
            out[program, case[1]] = passed
            counts[0 if passed else 1] += 1
    if built and seen != set(names.values()):
        raise Unread(f"never ran: {', '.join(sorted(set(names.values()) - seen))}")
    out["workspace", "(build)"] = built
    return out


def report(verdicts: Verdicts) -> str:
    red = sum(not passed for passed in verdicts.values())
    lines = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        f'<testsuites><testsuite name="workspace" tests="{len(verdicts)}" failures="{red}">',
    ]
    for (program, test), passed in verdicts.items():
        end = "/>" if passed else '><failure message="failed"/></testcase>'
        lines.append(f"<testcase classname={quoteattr(program)} name={quoteattr(test)}{end}")
    return "\n".join([*lines, "</testsuite></testsuites>", ""])


def environment(root: str) -> dict[str, str]:
    """Lean's base run is in a fresh worktree: it builds on the build of the
    checkout it shares its git directory with."""
    env = dict(os.environ, CARGO_TERM_COLOR="never")
    if "CARGO_TARGET_DIR" not in env:
        ask = ["git", "-C", root, "rev-parse", "--path-format=absolute", "--git-common-dir"]
        said = subprocess.run(ask, capture_output=True, text=True)
        if said.returncode == 0:
            env["CARGO_TARGET_DIR"] = os.path.join(os.path.dirname(said.stdout.strip()), "target")
    return env


def main(args: Sequence[str]) -> int:
    if len(args) != 2:
        print("usage: python3 -I .pi/lean-roster.py <checkout> <report>", file=sys.stderr)
        return 64
    root, to = os.path.realpath(args[0]), args[1]
    command = ["cargo", "test", "--workspace", "--tests", "--locked", "--no-fail-fast"]
    run = subprocess.run(
        [*command, "--message-format=json-render-diagnostics"],
        cwd=root,
        env=environment(root),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
    )
    # What cargo said, for the person who reads a red run.
    print("\n".join(l for l in run.stdout.splitlines() if not l.startswith('{"reason"')))
    try:
        verdicts = read(run.stdout.splitlines(), root)
        if run.returncode != 0 and all(verdicts.values()):
            raise Unread(f"cargo ended {run.returncode} and no test failed")
    except Unread as why:
        print(f"lean-roster: {why}", file=sys.stderr)
        return 2
    with open(to, "w", encoding="utf-8") as file:
        file.write(report(verdicts))
    return 0 if all(verdicts.values()) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
