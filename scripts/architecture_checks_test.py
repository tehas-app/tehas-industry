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


def entries():
    """The entries of this repository's configuration that count public
    items, by id."""
    with open(CONFIG, "rb") as f:
        cfg = tomllib.load(f)
    found = {e["id"]: e for e in cfg.get("check", []) + cfg.get("report", [])
             if e.get("id") in PUBLIC_ITEMS}
    return found


def counted(entry):
    """The lines of SRC the entry's pattern counts, through the script's
    own count()."""
    files = {"src/a.rs": SRC}
    base = {"id": "x", "rule": "R5", "what": "x", "files": ["**"], "max": 0,
            "pattern": entry["pattern"], "comment": entry.get("comment")}
    return [n for _, n, _ in architecture.count(base, ["src/a.rs"], files.get)]


class PublicItemForms(unittest.TestCase):
    def test_the_three_public_item_checks_are_there(self):
        self.assertEqual(set(entries()), PUBLIC_ITEMS)

    def test_each_form_is_counted_and_a_restricted_one_is_not(self):
        for name, entry in sorted(entries().items()):
            self.assertEqual(counted(entry), [1, 2, 3, 4, 5], name)


PLACE = "crates/gateway/src/adapter/mod.rs"


def check(name):
    """This repository's check of that id."""
    with open(CONFIG, "rb") as f:
        cfg = tomllib.load(f)
    return {e["id"]: e for e in cfg.get("check", [])}[name]


def place_text():
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
    with open(os.path.join(root, PLACE), encoding="utf-8") as f:
        return f.read()


def places(entry, files):
    """The places the entry counts in these files, through the script's own
    count()."""
    return [(p, n) for p, n, _ in architecture.count(entry, sorted(files), files.get)]


class GithubPathsPlace(unittest.TestCase):
    """The gateway adapter's one named place for GitHub paths is its
    classification module, which the mint and sign-in cut left holding none:
    the place holds no GitHub path, the paths check reads it like any other
    file, and a path written into it is a rise the ratchet refuses
    (tehas-app/tehas-industry#2618; the place moved to this file at the cut
    tehas-app/tehas-industry#2819)."""

    def test_the_place_holds_no_github_path_and_both_checks_read_none_there(self):
        text = place_text()
        self.assertEqual(places(check("github-rest-paths"), {PLACE: text}), [])
        self.assertEqual(places(check("github-rest-paths-place"), {PLACE: text}), [])

    def test_a_github_path_outside_the_place_is_still_counted(self):
        files = {PLACE: place_text(),
                 "crates/gateway/src/adapter/elsewhere.rs":
                 'const S: &str = "/search/issues";\n'}
        self.assertEqual([p for p, _ in places(check("github-rest-paths"), files)],
                         ["crates/gateway/src/adapter/elsewhere.rs"])

    def test_a_github_path_added_to_the_place_is_counted_as_a_rise(self):
        files = {PLACE: place_text() + 'const R: &str = "/repos/x/y";\n'}
        entry = check("github-rest-paths-place")
        self.assertEqual([p for p, _ in places(entry, files)], [PLACE])
        self.assertGreater(len(places(entry, files)), entry["max"])
        self.assertEqual([p for p, _ in places(check("github-rest-paths"), files)],
                         [PLACE])


if __name__ == "__main__":
    unittest.main()
