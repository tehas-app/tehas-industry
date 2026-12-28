#!/usr/bin/env python3
# Copyright 2026 Jani Tarvainen
# SPDX-License-Identifier: Apache-2.0
"""Tests of this repository's public item checks: the three entries of
.tehas/architecture.toml that count public items by pattern, the
public-items measure and the two settings checks that say they count as
public-items counts (tehas-app/tehas-industry#2615), and the GitHub paths
checks with the gateway adapter's one named place for its two routes
(tehas-app/tehas-industry#2618).

These tests live beside the vendored scripts/architecture_test.py rather
than in it: that file belongs to tehas-standard, every tehas repository
holds the same bytes for it, and scripts/architecture.py refuses an
edited copy. A test that names this repository's check ids can only live
in a file this repository owns.

Run: python3 -I scripts/architecture_checks_test.py"""

import os
import sys
import tomllib
import unittest
from collections.abc import Callable, Iterable, Mapping
from typing import TypedDict

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import architecture  # noqa: E402

CONFIG = os.path.join(os.path.dirname(os.path.abspath(__file__)),
                      "..", ".tehas", "architecture.toml")

# One public item of each form the pattern must take, one plain form, and
# a restricted one it must leave out: restricted visibility stays outside
# the count, as it has been (tehas-app/tehas-industry#2615).
SRC = "\n".join([
    "pub fn plain() {}",                        # 1
    "pub async fn waited() {}",                 # 2
    "pub const fn counted() -> u8 { 0 }",       # 3
    "pub unsafe fn raw() {}",                   # 4
    "pub const unsafe fn both() {}",            # 5
    "pub(crate) async fn held() {}",            # 6
])

PUBLIC_ITEMS = {"public-items", "settings-root-items", "settings-items"}

# The script's own count(), with the types that its file does not give.
COUNT: Callable[[Mapping[str, object], Iterable[str], Callable[[str], str | None]],
                list[tuple[str, int, str]]] = architecture.count


class Entry(TypedDict, total=False):
    """What these tests read of an entry of the configuration."""
    id: str
    files: list[str]
    allowed: list[str]
    max: int
    pattern: str
    comment: str


def entries() -> dict[str, Entry]:
    """The entries of this repository's configuration that count public
    items, by id."""
    with open(CONFIG, "rb") as f:
        cfg = tomllib.load(f)
    found: dict[str, Entry] = {e["id"]: e for e in cfg.get("check", []) + cfg.get("report", [])
             if e.get("id") in PUBLIC_ITEMS}
    return found


def counted(entry: Entry) -> list[int]:
    """The lines of SRC the entry's pattern counts, through the script's
    own count()."""
    files = {"src/a.rs": SRC}
    base = {"id": "x", "rule": "R5", "what": "x", "files": ["**"], "max": 0,
            "pattern": entry["pattern"], "comment": entry.get("comment")}
    return [n for _, n, _ in COUNT(base, ["src/a.rs"], files.get)]


class PublicItemForms(unittest.TestCase):
    def test_the_three_public_item_checks_are_there(self) -> None:
        self.assertEqual(set(entries()), PUBLIC_ITEMS)

    def test_each_form_is_counted_and_a_restricted_one_is_not(self) -> None:
        for name, entry in sorted(entries().items()):
            self.assertEqual(counted(entry), [1, 2, 3, 4, 5], name)


def check(name: str) -> Entry:
    """This repository's check of that id."""
    with open(CONFIG, "rb") as f:
        cfg = tomllib.load(f)
    found: dict[str, Entry] = {e["id"]: e for e in cfg.get("check", [])}
    return found[name]


def place_text() -> str:
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
    with open(os.path.join(root, PLACE), encoding="utf-8") as f:
        return f.read()


def places(entry: Entry, files: dict[str, str]) -> list[tuple[str, int]]:
    """The places the entry counts in these files, through the script's own
    count()."""
    return [(p, n) for p, n, _ in COUNT(entry, sorted(files), files.get)]


PLACE = "crates/gateway/src/adapter/app.rs"


class GithubPathsPlace(unittest.TestCase):
    """The gateway adapter's one named place for its own GitHub paths is
    its App module, which holds the four the listener makes of its own:
    the paths check lets that file go by its `allowed` entry, the companion
    check counts it at those four alone, and a fifth path written into it
    is a rise the ratchet refuses (tehas-app/tehas-industry#2618; the place
    moved to this file when the GitHub client crate left the tree with its
    seventh alpha's trains)."""

    def test_the_named_place_is_allowed_and_counted_by_the_companion(self) -> None:
        self.assertIn(PLACE, check("github-rest-paths")["allowed"])
        self.assertEqual(check("github-rest-paths-place")["files"], [PLACE])

    def test_the_place_holds_its_four_named_paths_alone(self) -> None:
        entry = check("github-rest-paths-place")
        self.assertEqual(len(places(entry, {PLACE: place_text()})), entry["max"])

    def test_a_github_path_outside_the_place_is_still_counted(self) -> None:
        files = {PLACE: place_text(),
                 "crates/gateway/src/adapter/elsewhere.rs":
                 'const S: &str = "/search/issues";\n'}
        self.assertEqual([p for p, _ in places(check("github-rest-paths"), files)],
                         ["crates/gateway/src/adapter/elsewhere.rs"])

    def test_a_github_path_added_to_the_place_is_counted_as_a_rise(self) -> None:
        files = {PLACE: place_text() + 'const R: &str = "/repos/x/y";\n'}
        entry = check("github-rest-paths-place")
        self.assertEqual(len(places(entry, files)), entry["max"] + 1)
        self.assertGreater(len(places(entry, files)), entry["max"])


if __name__ == "__main__":
    unittest.main()
