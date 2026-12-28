#!/usr/bin/env python3
"""Tests of .pi/lean-roster.py on a workspace of two crates, whose test
programs have the same name. Needs cargo, no network.
Run: python3 -I scripts/lean_roster_test.py"""

import os
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

ROSTER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".pi", "lean-roster.py")
MIXED = """
#[test]
fn good() {}
#[test]
fn red() { println!("test invented ... ok"); panic!("red") }
#[test]
#[ignore]
fn skipped() {}
#[test]
#[should_panic]
fn panics() { panic!("as it should") }
"""


class Roster(unittest.TestCase):
    def setUp(self) -> None:
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = os.path.realpath(held.name)
        self.write("Cargo.toml", '[workspace]\nmembers = ["crates/*"]\nresolver = "2"\n')
        for name in ("a", "b"):
            package = f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2021"\n'
            self.write(f"crates/{name}/Cargo.toml", package)
            self.write(f"crates/{name}/src/lib.rs", "")
            self.write(f"crates/{name}/tests/it/main.rs", "mod m;\n")
            self.write(f"crates/{name}/tests/it/m.rs", "#[test]\nfn good() {}\n")
        subprocess.run(["cargo", "generate-lockfile", "--offline", "-q"], cwd=self.root, check=True)

    def write(self, path: str, text: str) -> None:
        path = os.path.join(self.root, path)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as file:
            file.write(text)

    def run_it(self) -> tuple[int, dict[str, bool] | None]:
        """The exit and the verdicts, {name: passed}, or None with no report."""
        to = os.path.join(self.root, "report.xml")
        env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(self.root, "target"))
        run = subprocess.run(
            [sys.executable, "-I", ROSTER, self.root, to], env=env, capture_output=True, text=True
        )
        if not os.path.exists(to):
            return run.returncode, None
        cases = ET.parse(to).iter("testcase")
        return run.returncode, {
            f"{c.get('classname')} {c.get('name')}": c.find("failure") is None for c in cases
        }

    def test_each_program_is_named_by_its_package(self) -> None:
        code, said = self.run_it()
        self.assertEqual(code, 0)
        assert said is not None
        self.assertTrue(all(said.values()))
        for name in ("a::test::it m::good", "b::test::it m::good", "workspace (build)"):
            self.assertIn(name, said)

    def test_a_failure_an_ignored_test_and_what_a_test_prints(self) -> None:
        self.write("crates/a/tests/it/m.rs", MIXED)
        code, said = self.run_it()
        self.assertEqual(code, 1)
        assert said is not None
        of_a = {k: v for k, v in said.items() if k.startswith("a::test::it ")}
        want = {"(run)": True, "m::good": True, "m::red": False, "m::panics": True}
        self.assertEqual(of_a, {f"a::test::it {k}": v for k, v in want.items()})
        self.assertTrue(said["b::test::it m::good"])

    def test_a_build_that_breaks_is_a_failure(self) -> None:
        self.write("crates/a/tests/it/m.rs", "#[test]\nfn good() { nothing() }\n")
        self.assertEqual(self.run_it(), (1, {"workspace (build)": False}))

    def test_a_program_that_dies_is_a_failure(self) -> None:
        self.write("crates/a/tests/it/m.rs", "#[test]\nfn dies() { std::process::abort() }\n")
        code, said = self.run_it()
        self.assertEqual(code, 1)
        assert said is not None
        self.assertFalse(said["a::test::it (run)"])
        self.assertTrue(said["b::test::it m::good"])

    def printed(self, text: str) -> tuple[int, dict[str, bool] | None]:
        """The run with a test that prints `text` past the test harness."""
        out = f'std::io::Write::write_all(&mut std::io::stderr(), b"{text}").unwrap();'
        self.write("crates/a/tests/it/m.rs", f"#[test]\nfn good() {{ {out} }}\n")
        return self.run_it()

    def test_a_verdict_after_half_a_line_is_read(self) -> None:
        code, said = self.printed("half a line")
        self.assertEqual(code, 0)
        assert said is not None
        self.assertTrue(said["a::test::it m::good"])

    def test_results_that_do_not_add_up_leave_no_report(self) -> None:
        self.assertEqual(self.printed("test invented ... ok\\n"), (2, None))


if __name__ == "__main__":
    unittest.main()
