#!/usr/bin/env python3
# Copyright 2026 Jani Tarvainen
# SPDX-License-Identifier: Apache-2.0
"""Move the changelog fragments of changelog.d/ into CHANGELOG.md.

    collect_changelog.py [--section NAME] [--print | --check] [ROOT]

A pull request does not edit CHANGELOG.md, where two open ones conflict. It
adds its entry in a file of its own: changelog.d/<issue>.md, or the branch's
name with each "/" a "-" when there is no issue. A fragment is written as the
entry will read. It may put lines under "### " headings; it holds no "# " or
"## " heading.

The names and the form are those of tehas-app/tehas-factory, whose own
collector is a task of its workspace. This file is the same in every other
tehas repository that has it: change it in all of them together. A line
written into CHANGELOG.md by hand stays where it is.

The release runs this once: the fragments go to the end of the section NAME
(Unreleased when not given), issue numbers first, and their files are removed.
Lines under a "### " heading join the section's own heading of that name.

--print writes the result to standard output and changes no file. --check
only says whether a fragment waits. ROOT is the repository, else the one this
script is in.

Exit 0 when done, with nothing to collect too; 1 for a fragment that cannot
be taken, a section that is not there, or, with --check, one that waits; 2
for a bad command line.
"""
import argparse
import re
import sys
from collections.abc import Sequence
from pathlib import Path


class Refused(Exception):
    """What cannot be collected, in words for the person who runs this."""


FENCE = re.compile(r" {0,3}(`{3,}|~{3,})(.*)$")


def headings(lines: list[str]) -> list[int]:
    """The index of each line that is a heading, so no line of a code block."""
    found: list[int] = []
    fence: str | None = None
    for i, line in enumerate(lines):
        mark = FENCE.match(line)
        if fence:
            closes = mark and mark[1][0] == fence[0] and len(mark[1]) >= len(fence)
            if mark and closes and not mark[2].strip():
                fence = None
        elif mark:
            fence = mark[1]
        elif re.match(r"#{1,6} ", line):
            found.append(i)
    if fence:
        raise Refused("a code block is not closed")
    return found


def trimmed(lines: list[str]) -> list[str]:
    """The lines without the empty ones at either end."""
    full = [i for i, line in enumerate(lines) if line.strip()]
    return lines[full[0]:full[-1] + 1] if full else []


def blocks(lines: list[str]) -> list[tuple[str, list[str]]]:
    """The text in parts: (heading or "", its lines), the first before any."""
    out: list[tuple[str, list[str]]] = [("", [])]
    at = set(headings(lines))
    for i, line in enumerate(lines):
        if i in at and line.startswith("### "):
            out.append((line.rstrip(), []))
        else:
            out[-1][1].append(line)
    return [(head, trimmed(body)) for head, body in out]


def fragments(root: Path) -> list[Path]:
    """The fragments' files, issue numbers first, each group in order."""
    files = [p for p in (root / "changelog.d").glob("*.md") if p.is_file()]

    def place(path: Path) -> tuple[int, int, str]:
        if re.fullmatch(r"[0-9]+", path.stem):
            return (0, int(path.stem), "")
        return (1, 0, path.stem)

    return sorted((p for p in files if p.name != "README.md"), key=place)


def collect(text: str, section: str, entries: Sequence[tuple[str, str]]) -> str:
    """`text` with the entries, (name, text) each, at the end of `section`."""
    lines = text.rstrip("\n").split("\n")
    tops = [i for i in headings(lines) if lines[i].startswith("## ")]
    named = re.compile(r"## \[?" + re.escape(section) + r"\]?( |$)")
    start = next((i for i in tops if named.match(lines[i])), None)
    if start is None:
        raise Refused(f'CHANGELOG.md has no section "## {section}"')
    end = next((i for i in tops if i > start), len(lines))
    parts = blocks(lines[start + 1:end])
    for name, entry in entries:
        try:
            words = entry.rstrip("\n").split("\n")
            if any(re.match(r"##? ", words[i]) for i in headings(words)):
                raise Refused('it holds a "# " or "## " heading')
            added = blocks(words)
        except Refused as why:
            raise Refused(f"{name}: {why}") from None
        if not any(body for _, body in added):
            raise Refused(f"{name}: it is empty")
        for head, body in added:
            if not body:
                continue
            own = next((p for p in parts if p[0] == head), None)
            if own is None:
                # The changes are read first, whichever entry came first.
                at = 1 if head == "### Changes" else len(parts)
                parts.insert(at, (head, body))
            else:
                # A list goes on; anything else is a paragraph of its own.
                last = own[1][-1] if own[1] else ""
                listed = body[0].startswith("- ") and re.match(r"- |  ", last)
                own[1].extend(([] if listed or not own[1] else [""]) + body)
    out = lines[:start + 1]
    for head, body in parts:
        if head:
            out += ["", head]
        if body:
            out += ["", *body]
    rest = lines[end:]
    return "\n".join(out + ([""] + rest if rest else [])) + "\n"


def main(argv: Sequence[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--section", default="Unreleased")
    how = parser.add_mutually_exclusive_group()
    how.add_argument("--print", action="store_true", dest="show")
    how.add_argument("--check", action="store_true")
    parser.add_argument("root", nargs="?", type=Path, default=Path(__file__).resolve().parent.parent)
    args = parser.parse_args(argv)
    files = fragments(args.root)
    names = [f"changelog.d/{p.name}" for p in files]
    if args.check:
        for name in names:
            print(f"{name} waits for scripts/collect_changelog.py", file=sys.stderr)
        return 1 if names else 0
    log = args.root / "CHANGELOG.md"
    try:
        text = log.read_text(encoding="utf-8")
        entries = [(n, p.read_text(encoding="utf-8")) for n, p in zip(names, files)]
        done = collect(text, args.section, entries) if entries else text
    except (Refused, OSError, UnicodeDecodeError) as why:
        print(f"collect_changelog: {why}", file=sys.stderr)
        return 1
    if args.show:
        sys.stdout.write(done)
        return 0
    if entries:
        log.write_text(done, encoding="utf-8")
        for name, path in zip(names, files):
            path.unlink()
            print(name)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
