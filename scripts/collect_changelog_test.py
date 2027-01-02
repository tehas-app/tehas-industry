#!/usr/bin/env python3
# Copyright 2026 Jani Tarvainen
# SPDX-License-Identifier: Apache-2.0
"""The laws of collect_changelog.py."""
import contextlib
import importlib.util
import io
import tempfile
import unittest
from pathlib import Path

SPEC = importlib.util.spec_from_file_location(
    "collect_changelog", Path(__file__).resolve().parent / "collect_changelog.py")
assert SPEC and SPEC.loader
cc = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(cc)

LOG = """# Changelog

Words about it.

## Unreleased

- One.
  More of one.

### Adopter action

- Do a.

## v1.0.0 (2026-01-01)

- Old.
"""


class Collect(unittest.TestCase):
    def test_entries_join_the_section_and_its_headings(self) -> None:
        got = cc.collect(LOG, "Unreleased", [
            ("2.md", "- Two.\n\n### Adopter action\n\n- Do b.\n"),
            ("3.md", "### Known\n\n- K.\n")])
        self.assertEqual(got, LOG.replace("More of one.\n", "More of one.\n- Two.\n").replace(
            "- Do a.\n", "- Do a.\n- Do b.\n\n### Known\n\n- K.\n"))

    def test_the_factory_s_form_puts_the_changes_first(self) -> None:
        got = cc.collect("# C\n\n## Unreleased\n\n## v1\n", "Unreleased", [
            ("1.md", "### Known issues\n\n- K.\n"),
            ("2.md", "### Changes\n\n- A.\n\n### Known issues\n\n- L.\n")])
        self.assertEqual(got, "# C\n\n## Unreleased\n\n### Changes\n\n- A.\n\n"
                              "### Known issues\n\n- K.\n- L.\n\n## v1\n")

    def test_an_empty_section_takes_its_first_entry(self) -> None:
        got = cc.collect("# C\n\n## Unreleased\n\n## v1\n\n- Old.\n", "Unreleased", [("a.md", "- A.")])
        self.assertEqual(got, "# C\n\n## Unreleased\n\n- A.\n\n## v1\n\n- Old.\n")
        got = cc.collect("# C\n\n## Unreleased\n", "Unreleased", [("a.md", "- A.")])
        self.assertEqual(got, "# C\n\n## Unreleased\n\n- A.\n")

    def test_a_section_is_found_by_its_whole_name(self) -> None:
        log = "# C\n\n## std5.10\n\n- Ten.\n\n## [std5.1] (2026-01-01)\n\n- One.\n"
        got = cc.collect(log, "std5.1", [("a.md", "- A.")])
        self.assertEqual(got, log + "- A.\n")
        with self.assertRaises(cc.Refused):
            cc.collect(log, "std5", [("a.md", "- A.")])

    def test_a_paragraph_stands_apart_from_the_text_before_it(self) -> None:
        got = cc.collect("## Unreleased\n\nText.\n", "Unreleased", [("a.md", "Words.")])
        self.assertEqual(got, "## Unreleased\n\nText.\n\nWords.\n")

    def test_a_heading_in_a_code_block_is_text(self) -> None:
        entry = "- A:\n\n```\n## not one\n### nor this\n```"
        got = cc.collect(LOG, "Unreleased", [("a.md", entry)])
        self.assertIn(entry + "\n\n### Adopter action\n", got)

    def test_what_cannot_be_taken_is_named(self) -> None:
        for entry, why in [("## v2\n\n- A.", "heading"), ("# T\n- A.", "heading"),
                           ("", "empty"), ("### Known\n", "empty"), ("- A\n```\nx", "not closed")]:
            with self.assertRaises(cc.Refused) as said:
                cc.collect(LOG, "Unreleased", [("7.md", entry)])
            self.assertIn("7.md", str(said.exception))
            self.assertIn(why, str(said.exception))


class Run(unittest.TestCase):
    def setUp(self) -> None:
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name)
        (self.root / "CHANGELOG.md").write_text(LOG)

    def add(self, **files: str) -> None:
        (self.root / "changelog.d").mkdir(exist_ok=True)
        for name, text in files.items():
            (self.root / "changelog.d" / f"{name.strip('_')}.md").write_text(text)

    def run_it(self, *args: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = cc.main([*args, str(self.root)])
        return rc, out.getvalue(), err.getvalue()

    def log(self) -> str:
        return (self.root / "CHANGELOG.md").read_text()

    def test_fragments_are_taken_in_order_and_removed(self) -> None:
        self.add(fix="- Named.", _10="- Ten.", _9="- Nine.", README="About this directory.")
        rc, out, _ = self.run_it()
        self.assertEqual((rc, out.split()), (0, ["changelog.d/9.md", "changelog.d/10.md", "changelog.d/fix.md"]))
        self.assertIn("More of one.\n- Nine.\n- Ten.\n- Named.\n", self.log())
        self.assertEqual([p.name for p in (self.root / "changelog.d").iterdir()], ["README.md"])

    def test_nothing_to_collect_changes_nothing(self) -> None:
        self.assertEqual(self.run_it()[0], 0)
        self.assertEqual(self.run_it("--check")[0], 0)
        self.assertEqual(self.log(), LOG)

    def test_an_edit_by_hand_still_works(self) -> None:
        by_hand = LOG.replace("- One.\n", "- By hand.\n- One.\n")
        (self.root / "CHANGELOG.md").write_text(by_hand)
        self.assertEqual(self.run_it()[0], 0)
        self.assertEqual(self.log(), by_hand)
        self.add(_1="- New.")
        self.assertEqual(self.run_it()[0], 0)
        self.assertEqual(self.log(), by_hand.replace("More of one.\n", "More of one.\n- New.\n"))

    def test_print_and_check_change_no_file(self) -> None:
        self.add(_1="- New.")
        rc, out, _ = self.run_it("--print")
        self.assertEqual((rc, "- New.\n" in out), (0, True))
        rc, _, err = self.run_it("--check")
        self.assertEqual((rc, "changelog.d/1.md" in err), (1, True))
        self.assertEqual(self.log(), LOG)
        self.assertTrue((self.root / "changelog.d/1.md").exists())

    def test_one_bad_fragment_leaves_every_file(self) -> None:
        self.add(_1="- New.", _2="## v9")
        rc, _, err = self.run_it()
        self.assertEqual((rc, "changelog.d/2.md" in err), (1, True))
        self.assertEqual(self.log(), LOG)
        self.assertTrue((self.root / "changelog.d/1.md").exists())

    def test_a_missing_section_is_said(self) -> None:
        self.add(_1="- New.")
        rc, _, err = self.run_it("--section", "v3")
        self.assertEqual((rc, '"## v3"' in err), (1, True))


if __name__ == "__main__":
    unittest.main()
