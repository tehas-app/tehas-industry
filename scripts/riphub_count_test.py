#!/usr/bin/env python3
# Copyright 2026 Jani Tarvainen
# SPDX-License-Identifier: Apache-2.0
"""Tests of scripts/riphub-count.py: its patterns, and its --commit, --write
and --gate on small throwaway git repositories. No network.
Run: python3 -I scripts/riphub_count_test.py"""

import contextlib
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from collections.abc import Mapping

sys.dont_write_bytecode = True

HERE = os.path.dirname(os.path.abspath(__file__))

_spec = importlib.util.spec_from_file_location("riphub_count", os.path.join(HERE, "riphub-count.py"))
assert _spec and _spec.loader
c = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(c)

FIELDS = (["pullRequest", "databaseId", "MILESTONED_EVENT", "[bot]"], ["createdAt", "pageInfo"])
HEADER = "package\tcount\tticket\twhy\n"


def cats(line: str) -> set[str]:
    found: set[str] = c.classify(line, FIELDS)
    return found


class Classify(unittest.TestCase):
    def test_the_word_in_any_case(self) -> None:
        for line in ("see GitHub", "GITHUB_APP_ID=1", "mod github;", "FactoryGithub"):
            self.assertIn("name", cats(line), line)

    def test_hosts(self) -> None:
        for line in ("https://api.github.com/x", "raw.githubusercontent.com/a", "acme.github.io", "FROM ghcr.io/a/b"):
            self.assertIn("host", cats(line), line)
        self.assertNotIn("host", cats("the github adapter"))

    def test_api_paths_as_strings_after_verbs_and_hosts(self) -> None:
        for line in ('get("/repos/{owner}/{name}")', 'if path == "/graphql" {', '"/search/issues?q=x"', 'Q::Get("/user".into())',
                     '"/users/acme"', '"/orgs/acme/members"', '"/app/installations"', "`GET /app`", '"/installation"',
                     "https://api.example.com/repos/acme/w", '.gh(&["api", "-X", "DELETE", "repos/o/r/labels/x"])',
                     "gh api graphql -f query=x", 'format!("repos/{repo}/issues/{n}")', "PATCH /repos/acme/web"):
            self.assertIn("api_path", cats(line), line)

    def test_paths_of_the_file_system_are_not_api_paths(self) -> None:
        for line in ("cd /app/ && ls", "/home/user/x", '"$TEHAS_HOME/repos/pi-rukas"', 'home.join("repos/widget")', '"app": {',
                     '"/app.js"', "/run/user/1000/bus", 'type Role = "system" | "user";', '"kind": "graphql"', "the `user` step"):
            self.assertNotIn("api_path", cats(line), line)

    def test_token_names_and_shapes(self) -> None:
        for line in ("GH_TOKEN=x", "env GITHUB_TOKEN", "TEHAS_GH_TOKEN", "GH_CYCLE_TOKEN", "GH_CONFIG_DIR=/g", '"ghp_abc"',
                     "ghs_x", "ghu_1", "gho_1", "ghr_1", "github_pat_11A", "\\nGH_TOKEN=1"):
            self.assertIn("token", cats(line), line)
        for line in ("plugh_x", "with_ghs_own_words", "TOKEN=1"):
            self.assertNotIn("token", cats(line), line)

    def test_gh_as_a_command(self) -> None:
        for line in ('Command::new("gh")', "gh api user", "`gh pr list`", "run gh-shim", "\\ngh auth token", "bin/gh"):
            self.assertIn("gh_call", cats(line), line)
        for line in ("high", "ghost", "through", "sigh", "ghi", "gh_stub"):
            self.assertNotIn("gh_call", cats(line), line)

    def test_identifiers_built_on_gh(self) -> None:
        for line in ("impl GhRunner for X", "gh_make()", "gh_stub", "GH_BOUND", "host_gh()", "t_gh_fail", "TEHAS_GH_BIN",
                     "RelayGh", "NoGh", "OPEN_GH", "GHRunner", "$GH_VERSION"):
            self.assertIn("gh_ident", cats(line), line)

    def test_unrelated_words_are_not_identifiers(self) -> None:
        for line in ("high", "ghost", "by_ghost", "highest_cpu", "Nightly", "millwright", "in_flight", "SIGHUP", "GNUPGHOME",
                     "GHSA-abcd-1234", "ABCDEFGH", "AbCdEfGh", "weightedArbs", "T8rN5vM2cL9kQw4Er6Ty1Ui3Op7As0Df5Gh2Jk8",
                     "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg0123456789abcdef", "ghs_cycle", "abcdefghij", "enough"):
            self.assertEqual(set(), cats(line) & {"gh_ident", "gh_call"}, line)

    def test_graphql_names_whole_only(self) -> None:
        self.assertIn("graphql", cats('v["pullRequest"]["databaseId"]'))
        self.assertIn("graphql", cats("acme-app[bot]"))
        self.assertIn("graphql", cats("MILESTONED_EVENT"))
        self.assertNotIn("graphql", cats("pullRequests my_databaseId DEMILESTONED_EVENT"))

    def test_shared_names_are_maybe(self) -> None:
        self.assertEqual({"maybe"}, cats("createdAt pageInfo"))

    def test_the_data_file_loads(self) -> None:
        sure, maybe = c.load_fields()
        self.assertIn("isCrossRepository", sure)
        self.assertIn("authorAssociation", sure)
        self.assertIn("createdAt", maybe)
        self.assertNotIn("createdAt", sure)

    def test_line_numbers_of_a_text(self) -> None:
        got = c.classify_text("fine\nGitHub here\n\nrun gh\n", FIELDS)
        self.assertEqual({2: {"name"}, 4: {"gh_call"}}, got)


class Count(unittest.TestCase):
    ENTRIES = [
        ("console/core/src/a.rs", b"use x;\nlet g = GhRunner::new(); // GitHub\nlet t = createdAt;\n"),
        ("console/github/src/lib.rs", b"fn f() {}\n"),
        ("crates/web/src/b.rs", b'run("gh");\nrun("gh"); // github\n'),
        ("docs/plans/2026-01-01-x.md", b"GitHub GitHub\n"),
        ("CHANGELOG.md", b"GitHub\n"),
        ("README.md", b"clean\n"),
        ("bin/blob", b"\0\0github"),
        ("link", None),
    ]

    def test_packages(self) -> None:
        self.assertEqual("console/core", c.package("console/core/src/a.rs"))
        self.assertEqual("(root files)", c.package("README.md"))
        self.assertEqual("scripts", c.package("scripts/x/y.sh"))
        self.assertEqual("docs", c.package("docs/a.md"))

    def test_allowlist_globs(self) -> None:
        globs = ["docs/plans/", "CHANGELOG.md", "api/surface-*.txt", "*/Cargo.lock"]
        self.assertTrue(c.allowed("docs/plans/log.d/1.md", globs))
        self.assertTrue(c.allowed("api/surface-2.0.txt", globs))
        self.assertTrue(c.allowed("a/b/Cargo.lock", globs))
        self.assertIsNone(c.allowed("docs/plansx/a.md", globs))
        self.assertIsNone(c.allowed("x/CHANGELOG.md", globs))

    def test_read_allow_drops_comments(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "a.allow")
            with open(p, "w") as h:
                h.write("# head\n.github/ # 1\n\nCHANGELOG.md # 6 changelog\n")
            self.assertEqual([".github/", "CHANGELOG.md"], c.read_allow(p))

    def test_counts_per_package_and_category(self) -> None:
        r = c.count(self.ENTRIES, ["docs/plans/", "CHANGELOG.md", "never/"], FIELDS)
        rep = c.report(r)
        core = rep["packages"]["console/core"]
        self.assertEqual((1, 1, 1, 1, 1), (core["name"], core["gh_ident"], core["total"], core["files"], core["maybe"]))
        web = rep["packages"]["crates/web"]
        self.assertEqual((1, 2, 2), (web["name"], web["gh_call"], web["total"]))
        self.assertEqual(1, rep["packages"]["console/github"]["path"])
        self.assertNotIn("docs/plans", rep["packages"])
        self.assertNotIn("(root files)", rep["packages"])
        self.assertEqual(4, rep["total"]["total"])
        self.assertEqual(["console/github"], rep["deleted"])
        self.assertEqual(3, rep["total_without_deleted"]["total"])
        self.assertEqual(["never/"], rep["unused_globs"])
        self.assertIn("| crates/web | 1 |", c.table(rep))

    def test_check_fails_on_a_rise_and_passes_a_move(self) -> None:
        rep = c.report(c.count(self.ENTRIES, [], FIELDS))
        was = {"total": dict(rep["total"]), "packages": {k: v["total"] for k, v in rep["packages"].items()}}
        self.assertEqual(([], []), c.check(rep, was))
        moved = json.loads(json.dumps(was))
        moved["packages"]["crates/web"] -= 1
        moved["packages"]["console/core"] += 1
        fail, note = c.check(rep, moved)
        self.assertEqual([], fail)
        self.assertEqual(["crates/web"], [n[0] for n in note])
        lower = json.loads(json.dumps(was))
        lower["total"]["total"] -= 1
        self.assertEqual(["total"], [f[0] for f in c.check(rep, lower)[0]])


# A clean repository: one package counts one line, the ceiling and the
# exceptions say so, and .tehas/ is allowed, so its own files count nothing.
CEILING_OK = ('{\n "packages": {\n  "crates/web": 1\n },\n "total": {\n  "api_path": 0,\n  "gh_call": 0,\n'
              '  "gh_ident": 0,\n  "graphql": 0,\n  "host": 0,\n  "name": 1,\n  "path": 0,\n  "token": 0,\n  "total": 1\n }\n}\n')
CLEAN = {
    "README.md": "clean\n",
    "crates/web/src/a.rs": "// GitHub\nfn f() {}\n",
    ".tehas/no-github.allow": "# allowed\n.tehas/ # 2\n",
    ".tehas/riphub-graphql-fields.txt": "pullRequest\n?createdAt\n",
    ".tehas/riphub-count.max": CEILING_OK,
    ".tehas/riphub-exceptions.tsv": HEADER + "crates/web\t1\tacme/widget#12\tthe adapter moves out\n",
}


class Repo:
    """A throwaway git repository with these files committed."""

    def __init__(self, files: Mapping[str, str | None] | None = None, /, **changes: str | None) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        unittest.addModuleCleanup(self.tmp.cleanup)
        self.root = self.tmp.name
        self.git("init", "-q")
        tree: dict[str, str | None] = dict(CLEAN if files is None else files)
        tree.update(changes)
        for path, text in tree.items():
            if text is not None:
                self.put(path, text)
        self.commit()

    def git(self, *args: str) -> None:
        subprocess.run(["git", "-C", self.root, "-c", "user.name=t", "-c", "user.email=t@example.com",
                        "-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false", *args],
                       check=True, capture_output=True)

    def put(self, path: str, text: str) -> None:
        full = os.path.join(self.root, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w") as f:
            f.write(text)

    def commit(self) -> None:
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "x")

    def run(self, *args: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = c.main(["--repo", self.root, *args])
        return code, out.getvalue(), err.getvalue()

    def gate(self) -> tuple[int, list[str], str]:
        """The exit and the refusal lines of --gate on the head commit."""
        code, out, err = self.run("--commit", "HEAD", "--gate")
        return code, [l for l in out.split("\n") if l], err


def ceiling(packages: dict[str, int], **total: int) -> str:
    rec = {"packages": packages, "total": dict({k: 0 for k in c.CATS + ("total",)}, **total)}
    return json.dumps(rec, indent=1, sort_keys=True) + "\n"


class Commit(unittest.TestCase):
    def test_a_change_not_committed_does_not_move_the_count(self) -> None:
        r = Repo()
        r.put("crates/web/src/a.rs", "// GitHub\n// GitHub again\n")
        r.put("crates/web/src/new.rs", "// GitHub, not even added\n")
        r.git("add", "crates/web/src/new.rs")
        code, out, _ = r.run("--commit", "HEAD", "--json")
        self.assertEqual(code, 0)
        self.assertEqual(1, json.loads(out)["packages"]["crates/web"]["total"])
        code, out, _ = r.run("--json")
        self.assertEqual(3, json.loads(out)["packages"]["crates/web"]["total"])

    def test_an_older_commit_is_read_as_it_was(self) -> None:
        r = Repo()
        r.put("crates/web/src/a.rs", "// GitHub\n// GitHub again\n")
        r.commit()
        code, out, _ = r.run("--commit", "HEAD~1", "--json")
        self.assertEqual(1, json.loads(out)["packages"]["crates/web"]["total"])
        code, out, _ = r.run("--commit", "HEAD", "--json")
        self.assertEqual(2, json.loads(out)["packages"]["crates/web"]["total"])

    def test_a_bare_repository_needs_no_working_tree(self) -> None:
        r = Repo()
        bare = os.path.join(r.root, "bare.git")
        subprocess.run(["git", "clone", "-q", "--bare", r.root, bare], check=True, capture_output=True)
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = c.main(["--repo", bare, "--commit", "HEAD", "--gate"])
        self.assertEqual((code, out.getvalue()), (0, ""), err.getvalue())

    def test_the_allowlist_and_the_fields_are_those_of_the_commit(self) -> None:
        r = Repo(**{"crates/web/src/a.rs": "pullRequest\n"})
        r.put(".tehas/riphub-graphql-fields.txt", "nothing\n")
        r.put(".tehas/no-github.allow", "crates/\n")
        code, out, _ = r.run("--commit", "HEAD", "--json")
        self.assertEqual(1, json.loads(out)["packages"]["crates/web"]["graphql"])
        code, out, _ = r.run("--json")
        self.assertNotIn("crates/web", json.loads(out)["packages"])

    def test_a_commit_that_is_not_there_is_exit_2(self) -> None:
        code, out, err = Repo().run("--commit", "no-such-ref", "--gate")
        self.assertEqual((code, out), (2, ""))
        self.assertIn("no commit no-such-ref", err)

    def test_a_folder_that_is_no_repository_is_exit_2(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            err = io.StringIO()
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
                self.assertEqual(2, c.main(["--repo", d, "--commit", "HEAD", "--gate"]))
            self.assertIn("riphub-count:", err.getvalue())

    def test_a_tracked_symlink_is_not_counted(self) -> None:
        # The link's target names github.com and is a file that counts,
        # but neither the link's text nor what it points to is read.
        r = Repo(**{".tehas/no-github.allow": ".tehas/\nvendor/github.com/\n", "vendor/github.com/notes.md": "GitHub\n"})
        os.symlink("../../../vendor/github.com/notes.md", os.path.join(r.root, "crates/web/src/link"))
        r.commit()
        self.assertEqual(r.gate(), (0, [], ""))
        self.assertEqual(r.run("--gate"), (0, "", ""))

    def test_a_blob_git_cannot_give_is_exit_2(self) -> None:
        r = Repo()
        sha = subprocess.run(["git", "-C", r.root, "rev-parse", "HEAD:crates/web/src/a.rs"],
                             check=True, capture_output=True, text=True).stdout.strip()
        os.remove(os.path.join(r.root, ".git", "objects", sha[:2], sha[2:]))
        code, out, err = r.run("--commit", "HEAD", "--gate")
        self.assertEqual((code, out), (2, ""))
        self.assertIn(f"git cat-file gave no blob for {sha}", err)

    def test_a_missing_field_list_is_exit_2(self) -> None:
        code, _, err = Repo(**{".tehas/riphub-graphql-fields.txt": None}).run("--commit", "HEAD", "--gate")
        self.assertEqual(code, 2)
        self.assertIn(".tehas/riphub-graphql-fields.txt", err)

    def test_bad_usage_is_exit_64(self) -> None:
        r = Repo()
        for args in (["--gate", "--json"], ["--gate", "--write", "x"], ["--bogus"], ["--allow", "/no/such/file"]):
            with self.assertRaises(SystemExit) as e:
                r.run(*args)
            self.assertEqual(e.exception.code, 64, args)


class Write(unittest.TestCase):
    def test_the_ceiling_has_the_shape_of_the_one_in_the_tree(self) -> None:
        r = Repo(**{"crates/zero/src/a.rs": "createdAt\n", "docs/x.md": "run gh\nGitHub\n"})
        mx = os.path.join(r.root, "out.max")
        code, _, _ = r.run("--commit", "HEAD", "--write", mx)
        self.assertEqual(code, 0)
        with open(mx) as h:
            got = h.read()
        self.assertEqual(got, '{\n "packages": {\n  "crates/web": 1,\n  "docs": 2\n },\n "total": {\n  "api_path": 0,\n'
                              '  "gh_call": 1,\n  "gh_ident": 0,\n  "graphql": 0,\n  "host": 0,\n  "name": 2,\n'
                              '  "path": 0,\n  "token": 0,\n  "total": 3\n }\n}\n')

    def test_the_ceiling_in_the_tree_has_that_shape(self) -> None:
        with open(os.path.join(os.path.dirname(HERE), c.CEILING)) as h:
            text = h.read()
        rec = json.loads(text)
        self.assertEqual(sorted(rec), ["packages", "total"])
        self.assertEqual(sorted(rec["total"]), sorted(c.CATS + ("total",)))
        self.assertEqual(text, json.dumps(rec, indent=1, sort_keys=True) + "\n")

    def test_the_command_writes_checks_and_prints_json(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "crates", "web", "src"))
            with open(os.path.join(d, "crates", "web", "src", "a.rs"), "w") as h:
                h.write("// GitHub\n")
            fields = os.path.join(d, "fields.txt")
            with open(fields, "w") as h:
                h.write("pullRequest\n")
            subprocess.run(["git", "init", "-q", d], check=True)
            subprocess.run(["git", "-C", d, "add", "-A"], check=True)
            mx = os.path.join(d, "max.json")
            how = ["--repo", d, "--allow", "none", "--fields", fields]
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(0, c.main(how + ["--json", "--write", mx]))
                self.assertEqual(0, c.main(how + ["--check", mx]))
                with open(os.path.join(d, "crates", "web", "src", "a.rs"), "a") as h:
                    h.write("// more GitHub\n")
                self.assertEqual(1, c.main(how + ["--check", mx]))
            self.assertEqual(1, json.loads(out.getvalue().split("\n| ")[0])["total"]["name"])

    def test_a_ceiling_just_written_holds_at_the_gate(self) -> None:
        r = Repo(**{".tehas/riphub-count.max": "stale\n", "docs/x.md": "run gh\n",
                    ".tehas/riphub-exceptions.tsv": HEADER + "crates/web\t1\tacme/widget#12\tmoves\ndocs\t1\tacme/widget#13\tmoves\n"})
        self.assertEqual(r.gate()[0], 1)
        r.run("--write", os.path.join(r.root, c.CEILING))
        r.commit()
        self.assertEqual(r.gate()[:2], (0, []))


class Gate(unittest.TestCase):
    def refused(self, says: str, **changes: str | None) -> list[str]:
        code, lines, err = Repo(**changes).gate()
        self.assertEqual(code, 1, err)
        self.assertTrue(any(says in l for l in lines), lines)
        return lines

    def test_a_clean_commit_holds_and_prints_nothing(self) -> None:
        self.assertEqual(Repo().gate(), (0, [], ""))

    def test_the_working_tree_is_gated_as_well(self) -> None:
        r = Repo()
        self.assertEqual(r.run("--gate")[:2], (0, ""))
        r.put("crates/web/src/a.rs", "// GitHub\n// GitHub\n")
        code, out, _ = r.run("--gate")
        self.assertEqual(code, 1)
        self.assertIn("in the working tree", out)

    def test_comments_and_empty_lines_of_the_exceptions_are_no_rows(self) -> None:
        text = HEADER + "# a note\n\ncrates/web\t1\tacme/widget#12\tmoves\n\n# done\n"
        self.assertEqual(Repo(**{c.EXCEPTIONS: text}).gate()[:2], (0, []))

    def test_an_absent_ceiling(self) -> None:
        self.refused(".tehas/riphub-count.max is absent at HEAD", **{c.CEILING: None})

    def test_a_ceiling_that_does_not_parse(self) -> None:
        self.refused("does not parse", **{c.CEILING: "{\"packages\": {\n"})
        self.refused("does not parse", **{c.CEILING: "{\"packages\": {}, \"total\": {\"name\": \"1\"}}\n"})
        self.refused("does not parse", **{c.CEILING: "[1]\n"})

    def test_a_ceiling_that_differs_in_a_package(self) -> None:
        lines = self.refused("differs from the measurement in 1 place: crates/web 2, measured 1",
                             **{c.CEILING: ceiling({"crates/web": 2}, name=1, total=1)})
        self.assertEqual(len(lines), 1, lines)

    def test_a_ceiling_that_differs_in_a_category_total(self) -> None:
        self.refused("in 2 places: total name 3, measured 1; total total 3, measured 1",
                     **{c.CEILING: ceiling({"crates/web": 1}, name=3, total=3)})

    def test_a_ceiling_that_lacks_a_category(self) -> None:
        rec = json.loads(CEILING_OK)
        del rec["total"]["token"]
        self.refused("total token absent, measured 0", **{c.CEILING: json.dumps(rec)})

    def test_a_ceiling_with_a_row_the_measurement_does_not_have(self) -> None:
        # (root files) stands (README.md) but counts nothing: --write leaves it out.
        for n in (0, 2):
            lines = self.refused("has a row for package (root files), which the measurement does not have",
                                 **{c.CEILING: ceiling({"crates/web": 1, "(root files)": n}, name=1, total=1)})
            self.assertEqual(len(lines), 1 + bool(n), lines)

    def test_a_ceiling_with_a_key_in_total_that_is_no_category(self) -> None:
        for key in ("maybe", "files", "names"):
            rec = json.loads(CEILING_OK)
            rec["total"][key] = 0
            lines = self.refused(f"has the key {key} in total, which is not a category or total", **{c.CEILING: json.dumps(rec)})
            self.assertEqual(len(lines), 1, lines)

    def test_a_long_difference_names_a_few_and_counts_the_rest(self) -> None:
        many = {f"pkg{i}": 1 for i in range(8)}
        many["crates/web"] = 1
        lines = self.refused("in 8 places: pkg0 1, measured 0;", **{c.CEILING: ceiling(many, name=1, total=1)})
        self.assertTrue(any(l.endswith("; and 3 more") for l in lines), lines)

    def test_a_package_measured_without_its_row(self) -> None:
        lines = self.refused("package crates/web counts 1 at HEAD and has no row in .tehas/riphub-exceptions.tsv",
                             **{c.EXCEPTIONS: HEADER})
        self.assertEqual(len(lines), 1, lines)
        self.refused("package crates/web counts 1", **{c.EXCEPTIONS: None})

    def test_an_absent_exceptions_file_is_no_header_fault(self) -> None:
        code, lines, _ = Repo(**{c.EXCEPTIONS: None}).gate()
        self.assertEqual(code, 1)
        self.assertFalse(any("header" in l for l in lines), lines)

    def test_a_row_with_an_empty_why(self) -> None:
        self.refused("line 2 (crates/web) gives no why", **{c.EXCEPTIONS: HEADER + "crates/web\t1\tacme/widget#12\t  \n"})

    def test_a_row_with_a_ticket_not_owner_repo_n(self) -> None:
        for ticket in ("#12", "acme/widget", "acme/widget#0", "acme/widget#x", "acme widget#1", "a/b/c#1", "acme/widget#-1", ""):
            self.refused("not owner/repo#N", **{c.EXCEPTIONS: HEADER + f"crates/web\t1\t{ticket}\tmoves\n"})
        good = HEADER + "crates/web\t1\tA_c.m-e/w.i_d-get#7\tmoves\n"
        self.assertEqual(Repo(**{c.EXCEPTIONS: good}).gate()[0], 0)

    def test_a_row_whose_count_is_not_a_number(self) -> None:
        for num in ("one", "", "-1", "1.0"):
            self.refused("not a number", **{c.EXCEPTIONS: HEADER + f"crates/web\t{num}\tacme/widget#12\tmoves\n"})

    def test_a_row_whose_count_is_not_the_measured_one(self) -> None:
        self.refused("line 2 (crates/web) says 2, measured 1", **{c.EXCEPTIONS: HEADER + "crates/web\t2\tacme/widget#12\tmoves\n"})

    def test_a_package_measured_zero_counts_0(self) -> None:
        rows = HEADER + "crates/web\t1\tacme/widget#12\tmoves\n(root files)\t0\tacme/widget#13\tclean now\n"
        self.assertEqual(Repo(**{c.EXCEPTIONS: rows}).gate()[:2], (0, []))
        rows = HEADER + "crates/web\t1\tacme/widget#12\tmoves\n(root files)\t4\tacme/widget#13\tclean now\n"
        self.refused("((root files)) says 4, measured 0", **{c.EXCEPTIONS: rows})

    def test_a_row_naming_a_gone_package(self) -> None:
        rows = HEADER + "crates/web\t1\tacme/widget#12\tmoves\nconsole/github\t0\tacme/widget#13\tgone\n"
        lines = self.refused("line 3 names package console/github, which has no tracked file", **{c.EXCEPTIONS: rows})
        self.assertEqual(len(lines), 1, lines)

    def test_a_ceiling_naming_a_gone_package(self) -> None:
        lines = self.refused(".tehas/riphub-count.max at HEAD names package console/github, which has no tracked file",
                             **{c.CEILING: ceiling({"crates/web": 1, "console/github": 0}, name=1, total=1)})
        self.assertEqual(len(lines), 1, lines)

    def test_the_root_files_stand_while_a_file_stands_at_the_top(self) -> None:
        rows = HEADER + "crates/web\t1\tacme/widget#12\tmoves\n(root files)\t0\tacme/widget#13\tclean\n"
        self.assertEqual(Repo(**{c.EXCEPTIONS: rows}).gate()[0], 0)
        self.refused("names package (root files), which has no tracked file", **{c.EXCEPTIONS: rows, "README.md": None})

    def test_an_exceptions_file_without_its_header(self) -> None:
        self.refused("does not start with its header line", **{c.EXCEPTIONS: "crates/web\t1\tacme/widget#12\tmoves\n"})
        self.refused("does not start with its header line",
                     **{c.EXCEPTIONS: "# rows\n" + HEADER + "crates/web\t1\tacme/widget#12\tmoves\n"})

    def test_a_row_without_four_fields(self) -> None:
        for row in ("crates/web\t1\tacme/widget#12", "crates/web\t1\tacme/widget#12\tmoves\textra", "crates/web 1 acme/widget#12 moves"):
            self.refused("line 2 has", **{c.EXCEPTIONS: HEADER + row + "\n"})

    def test_a_package_on_two_rows(self) -> None:
        rows = HEADER + "crates/web\t1\tacme/widget#12\tmoves\ncrates/web\t1\tacme/widget#13\tmoves again\n"
        self.refused("has package crates/web on two rows, lines 2 and 3", **{c.EXCEPTIONS: rows})


if __name__ == "__main__":
    unittest.main()
