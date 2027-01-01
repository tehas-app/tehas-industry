#!/usr/bin/env python3
# Copyright 2026 Jani Tarvainen
# SPDX-License-Identifier: Apache-2.0
"""The architecture test: the mechanical checks of tehas-standard v2, v3, std4, std5 and std6.

    scripts/architecture.py [--config FILE] [--base REF] [--summary FILE] [--root DIR] [--force]

The rules are tehas-standard's coding standard
(https://github.com/tehas-app/tehas-standard: `v2/coding.md` sections 4
and 5, `v3/coding.md`, `std4/coding.md`, `std5/coding.md` and
`std6/coding.md` sections 4 and 5, `std6/architecture-script.md`). This
script is one file, the same in every repository that follows v2 or later:
tehas-standard's `tools/architecture.py`, copied byte for byte to
`scripts/architecture.py`, its sha256 the one in
`tools/architecture.py.sha256`. What it checks is the repository's own
`architecture.toml`. At v2 it does what the v2 script did, but for how it
reads tracked files (below).

Each `[[check]]` counts the places a regular expression matches in the
tracked files it names, outside the files where that knowledge is allowed.
The count is a ratchet:

- above its `max`, the check fails: the change spread knowledge or untyped
  data further;
- below its `max`, the check fails too, and says the new number: the pull
  request that lowers a count lowers its `max`, so it cannot rise again;
- a check whose `max` is above 0 must say `why`: the reason the count is
  not 0 yet, and what lowers it;
- with `--base REF` (the pull request's base), a `max` raised over the
  base's must come with a `why` that differs from the base's, and so must
  a check whose scope changed: any key that decides what is counted
  (`pattern`, `standard`, `only`, `never`, `files`, `allowed`, `mode`,
  `start`, `end`, `comment`), whose `why` must also not be empty, even at
  a `max` of 0. A check that is in the base must still be here.

A `[[report]]` counts and lists without failing, for what is judged in
review rather than checked (public items per module, for example). With
`--base`, a report in the base must still be here, and one whose scope
changed (its `top` included) must come with a new, non-empty `why`.

A check (or a report) names its `pattern`, or a `standard`: one of the
standard patterns below, the same in every repository, so the common
checks read their rules alike everywhere. A standard decides what
is counted on its own; a check that names one may not set pattern, mode,
start, end or comment. The Rust standards read the code without its
comments and with string contents blanked.
Three standards are allowlists and take `only` (what may be reached) and
`never` (what may not, though `only` allows it): `rust-inward` (module
paths from the crate root, through `crate::`, `super::`, `self::`, grouped
and multi-line `use`, inline modules and `mod x;`), `js-inward` (the
repository paths of relative imports, as globs, extensionless as written)
and `cargo-deps` (the packages a Cargo.toml depends on, dev-dependencies
left out). The others count fixed shapes: `rust-untyped-signature` (a signature
naming `Value`, across lines), `rust-untyped-field` (`Value` in a pub or
pub(...) field, an enum variant, a tuple struct or newtype, or an alias)
and `rust-public-item` (pub and pub(...) items, `pub use` and exported
macros included).

Apart from the standards, nothing here knows a language, and nothing knows
a repository. Modes: `lines` (default)
counts each line that matches. `spans` counts each span of lines that
opens on a line matching `start` and closes on the first line matching
`end` (a function's signature, say: from `fn` to `{` in Rust, from
`function` to `{` in JavaScript), once, if it matches anywhere in it; the
text from the `end` match on is left out. Lines whose first characters are
the check's `comment` prefix are skipped.

A tracked file is read as it is in the work tree. A symlink is not
followed, at the path or on the way to it: a target in the repository is
counted where it lives, once, and one outside it is not read. A dangling
link and a link loop are no file, like a directory. A file that begins
with a UTF-16 byte order mark is read as UTF-16, as a browser reads it;
any other as UTF-8, a byte that is not UTF-8 kept as it is. A file that
is there but cannot be read stops the run. A check whose files match no
tracked file it may count counts nothing and holds at any `max`: at v2 the
summary warns, from v3 it fails.

The repository says which standard it follows in `tehas.toml` at `--root`,
table `[standard]`: `url`, tehas-standard's, and `version`. Before v2 the
pointer was the one line of `.tehas/coding-standard`; it is read only for
`v1`, and the two files are never kept at once. `v1`, or no file, is the
code as it was before its first refactoring runs: the test says it is
skipped and passes; `--force` runs v2's checks anyway, to see the counts.
A value of another form, a file with no `[standard]` table, an unknown key in it,
and a symlink are refused. `[platform]` names the toolchains, each at a
major the standard allows; the other tables of `tehas.toml` have other
owners. Both files are read once.

The versions this script knows are the majors `v1`, `v2`, `v3`, `std4`,
`std5` and `std6`, and every minor of v2, v3, std4, std5 and std6: `vN.M`
or `stdN.M`, M a whole number with no leading zero, from 1 for v2 (`v2.1`)
and from 0 for the living lines v3, std4, std5 and std6, whose first
stamps are `v3.0`, `std4.0`, `std5.0` and `std6.0`
(`v3.12`; not `v2.0`, `v3.01` or `v3.1.2`). v1 has no minors. From std4
a major is named `stdN`, never `vN`, so a version of the standard is not
read as a product's release: `v4` is refused, naming `std4`. `std2` and
`std3` are read as `v2` and `v3`, the same lines, and `AGENTS.md` may
name either spelling. They are ordered by number (`v2.9` < `v2.10` <
`v3` < `std4` < `std5` < `std6`). A later major (`std7`, `std7.1`) is
refused by name: this script is tehas-standard std6, and std7 brings its
own. std4
adds no mechanical check: its rules run in the release gate and in
review, so a repository at std4 is checked as one at v3. std5 requires
three more checks where they apply (std5/coding.md R11, R13):
`kit-dom-outside-render`, `model-imports` and `model-property-test`. std6
adds no mechanical check: R17 to R19 are asked in review (std6/coding.md
§11), so a repository at std6 is checked as one at std5, with R1 to R19
to file its checks under. A minor is enforced as its major, with what each
version up to it adds (`REQUIRED`); a minor that adds a check comes with
the script of its tag, which the `architecture` job holds by its sha256.
The checks run at `v2` and every later version, in order:

- from v2, a check's `rule` is one of its version's rules: R1 to R10 at
  v2 and its minors, R1 to R14 at v3 and std4, R1 to R16 at std5, R1 to R19
  at std6, and their minors. A rule the version
  does not have is refused by name.
- from v3, `architecture.toml` holds R11 to R14's checks where they apply
  (`REQUIRED`), each a `[[check]]` under its rule, at any `max` with a
  `why`: the `kit-*` checks and `vendor-unlisted` where the repository has
  pages or views (an HTML, JavaScript or TypeScript file), `ts-strict` and
  `ts-escape` for JavaScript and TypeScript, `rs-escape` for Rust,
  `py-escape` for Python and `sh-escape` for shell scripts (by extension),
  `model-pure` where there are pages, views or a plugin, and
  `plugin-provider` in a plugin. Files under a `vendor` or `node_modules`
  directory, and a plugin's `dist/`, say nothing of what is written here.
- a plugin is a repository with `tehas-plugin.json` tracked at the root.
  There R11 to R14's checks and reports count in `src/` only: `dist/` is
  the host's to vet and the `plugin` job's to compare. Other rules read
  the whole repository.
- from v3, `AGENTS.md` names the same version as `[standard] version`: its
  first "tehas-standard vN" (or "vN.M") is that version, exactly.
- from v3, each exact pin of a toolchain (`PINS`) is within the major its
  `[platform]` key names: `channel` in `rust-toolchain.toml` (or the TOML
  form of `rust-toolchain`), `RUST_VERSION=` and `TSC_VERSION=` in a
  `versions.env` at the root or one directory down, `RUST_VERSION:`,
  `TSC_VERSION:` and `typescript@X` in `.github/workflows/`, and
  `"typescript"` in the root `package.json`: the places repositories keep
  their pins in. A deeper `versions.env` is a test fixture or a vendored
  copy, and is not read. A pin of a toolchain `[platform]` does not name
  fails. A value that is no exact version (`stable`, `^7.0`) is not
  compared, nor is a toolchain with no pin found; the summary says so for
  each, and neither fails, since the standard asks for the pin only where
  the repository has always kept one.

At v2 none of the v3 items is read, so a repository at v2 sees what it saw.

With `--base`, the base must be a commit here, and its files are read by
their git mode. An adopted standard only goes up: the head may not name a
lower standard than the base (by the higher of the base's two files, where
it has both), or none where the base names one, and a `[platform]` the base
names may not lose a toolchain. A base whose pointer is there but cannot be
read (not TOML, not UTF-8, a value that is no standard) is not a reason to
block its repair: the head must then name at least the highest version
the base's pointer files spell out anywhere in their text, and at least
v2, so nothing it could have meant can go down, and the summary says the
base was not compared. A run without `--base` (a push) compares with nothing: the
pull request's run guards the step, and a workflow that wants the guard on
a push passes the push's previous commit as `--base`.

Where the files are. tehas's own metadata lives in `.tehas/`: the
pointer is `.tehas/tehas.toml` and the checks `.tehas/architecture.toml`.
Each is read there when it is there, else at the root (`tehas.toml`,
`architecture.toml`), as before; a head that keeps both copies of one is
refused. Without `--config`, or with `--config` naming either of the two
paths, the base's configuration is found the same way in the base, so the
pull request that moves the files is compared with the base's root files.

The check libraries (from v2.1). tehas-standard writes the definitions of
the checks it shares, one library per language profile
(`checks/<profile>.toml` in the standard); a repository vendors each one it
uses, byte for byte from the tag it follows, as
`.tehas/checks/<profile>.toml`. A library holds `version = 1`, its
`profile` and `[[check]]` tables of `id`, `rule`, `what` and the keys that
decide what is counted: `pattern` or `standard`, `mode`, `comment`,
`start`, `end`. The repository's `[[check]]` of the same id holds the rest
(`files`, `allowed`, `only`, `never`, `max`, `why`): the two are merged by
id, and a repository check that sets a key the library defines is
refused. A library check no repository check names counts nothing. A
repository may keep checks of its own, with ids the libraries do not use.

The pin, in the pointer: `[checks] profiles` names the libraries the
repository uses, and `[sha256]` maps each vendored file (each library
named, and the scripts the repository copies from the standard, this one
among them) to its sha256. Each must be tracked, a regular file, and
match its hash as git holds it (the index blob, unchanged in the work
tree), each library named must be listed, and each must be used by a
check; otherwise the run stops. For a follower `[checks] synced` names the
stamp the files were synced from, and each run compares them with the files
of that stamp: one that differs is a warning, and so is what could not be
compared. A run that compares none says so in the same place. The base's checks are read with the base's
own libraries, held to the base's own pin, so a new library version that
changes a pattern is a changed scope, with its why. A library the base
names that is missing, off its pin or unreadable stops the run; the head's
are never read in its place.
Both tables are v2.1's: a pointer below v2.1 that holds one is refused.
Nothing is fetched: taking a version is copying its files and their
hashes, in a pull request.

Exit codes: 0 every check holds or the test is skipped, 1 a check fails, 2 the configuration or
the repository cannot be read. Needs python3 (3.11 or later) and git. No
network.
"""
# tehas-standard std6

import argparse
import datetime
import errno
import hashlib
import os
import posixpath
import re
import stat
import subprocess
import sys
import tomllib

CHECK_KEYS = {"id", "rule", "what", "pattern", "standard", "only", "never", "files", "allowed", "max", "why", "mode", "comment", "start", "end", "binding"}
CHECK_REQUIRED = {"id", "rule", "what", "files", "max"}
# Every key but these decides what a check counts, so changing it moves
# the count as surely as raising max does.
NOT_SCOPE = {"id", "rule", "what", "max", "why", "binding"}
SCOPE_DEFAULTS = {"allowed": [], "mode": "lines", "top": 10, "only": [], "never": []}
REPORT_KEYS = {"id", "rule", "what", "pattern", "standard", "only", "never", "files", "allowed", "top", "mode", "comment", "start", "end", "why"}
REPORT_REQUIRED = {"id", "rule", "what", "files"}
# What a standard fixes, so a check that names one cannot narrow it.
FIXED_BY_STANDARD = {"pattern", "mode", "comment", "start", "end"}
TOP_KEYS = {"version", "method", "review", "check", "report"}
MODES = {"lines", "spans"}
RULE = re.compile(r"R([1-9][0-9]*)")
SHOWN = 20

# The pointer, tehas.toml: this script owns [standard] and, for now,
# [platform]; other tables have other owners.
STANDARD_FILE = "tehas.toml"
OLD_STANDARD_FILE = ".tehas/coding-standard"  # the pointer's name before v2; read only for v1
CONFIG_FILE = "architecture.toml"
DOT = ".tehas"  # where tehas's own metadata lives; the root is the fallback

# The check libraries and the pin (from v2.1).
PINNED_FROM = "v2.1"
LIBRARY_DIR = ".tehas/checks"
LIBRARY_TOP = {"version", "profile", "check"}
LIBRARY_KEYS = {"id", "rule", "what", "pattern", "standard", "mode", "comment", "start", "end", "binding"}
DEFINED_BY_LIBRARY = LIBRARY_KEYS - {"id"}
PIN_TABLES = {"checks", "sha256"}
PROFILE = re.compile(r"[a-z][a-z0-9-]*")
SHA256 = re.compile(r"[0-9a-f]{64}")
STANDARD_KEYS = {"url", "version", "stamp"}
STANDARD_URL = "https://github.com/tehas-app/tehas-standard"  # the standard this script checks
PLATFORM_ALLOWED = {"rust": {"1.x"}, "typescript": {"7.x"}}  # each toolchain's majors at v2 to std6
SCRIPT = "std6"  # this script's tag: the highest major it knows
STANDARDS = ("v1", "v2", "v3", "std4", "std5", "std6")  # the majors it knows, in order
MINORED = ("v2", "v3", "std4", "std5", "std6")  # the majors whose minors (v2.1, v3.1, std4.1, std5.1, std6.1, ...) it knows
RULES = {"v2": 10, "v3": 14, "std4": 14, "std5": 16, "std6": 19}  # the last rule of each major: R1 to R10, R1 to R14 (std4 changes R13, adds no rule), R1 to R16 (std5 files R15 and R16's checks under them), R1 to R19 (std6: R17 to R19 asked in review, no check required)
ENFORCED = "v2"  # the lowest standard whose checks run; every later one runs them too
VERSION = re.compile(r"(v|std)([1-9][0-9]*)(?:\.(0|[1-9][0-9]*))?")  # vN before std4, stdN from it
STD_FROM = 4  # majors from here are named stdN, never vN, so a version of the
              # standard is not read as a product's release; std2 and std3
              # are read as v2 and v3, the same lines
LIVING_FROM = 3  # majors from here are born living lines: `vN` names the
                 # line, `vN.M` a stamp, `vN.0` the first, and a line pointer
                 # records the stamp it resolved to (proposals/v4-living-line.md
                 # §8, as the owner revised it on 2026-12-04: the living line
                 # begins with v3; the tables above grow at a major)
LIVING_SINCE = {"v2": "v2.1"}  # earlier majors ruled living on 2026-12-03, each
                               # with its first living stamp; a bare pointer
                               # with no stamp is the frozen major of history
STAMP_TAG = re.compile(r"v([1-9][0-9]*)\.([0-9][0-9]*)")  # a named stamp of a line: vN.M (the first stamps)
DATE_STAMP = re.compile(r"([0-9]{4}-[0-9]{2}-[0-9]{2})(?:\.([2-9]|[1-9][0-9]+))?")  # a stamp: its date tag
BINDING = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")  # the day a library check starts to fail
FROM_ENV = "TEHAS_STANDARD_FROM"  # where a follower fetches the standard from, for tests and mirrors

# What each version adds (from its coding.md): the checks architecture.toml
# must hold from that version on, each (id, rule, where it applies). A
# version requires every entry of itself and of the versions below it, so a
# minor that adds a check adds a key here ("v3.1") in its own script.
REQUIRED = {
    "v3": (
        ("kit-solid-import", "R11", "web"),
        ("kit-copy", "R11", "web"),
        ("kit-own-fetch", "R11", "web"),
        ("kit-raw-html", "R11", "web"),
        ("vendor-unlisted", "R11", "web"),
        ("ts-strict", "R12", "js"),
        ("ts-escape", "R12", "js"),
        ("rs-escape", "R12", "rust"),
        ("py-escape", "R12", "python"),
        ("sh-escape", "R12", "shell"),
        ("model-pure", "R13", "web or plugin"),
        ("plugin-provider", "R14", "plugin"),
    ),
    # std5/coding.md: a model pure through every import, its property test,
    # and a view drawn only in render files (tehas-app/tehas-standard#128)
    "std5": (
        ("kit-dom-outside-render", "R11", "web"),
        ("model-imports", "R13", "web or plugin"),
        ("model-property-test", "R13", "web or plugin"),
    ),
}
# Where a requirement applies, by the tracked files' extensions. Files under
# a `vendor` or `node_modules` directory are third-party code, and a
# plugin's `dist/` is built from its `src/`: neither says what is written here.
LANGUAGES = {
    "js": {".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".mts", ".cts"},
    "rust": {".rs"},
    "python": {".py"},
    "shell": {".sh", ".bash"},
}
PAGES = {".html", ".htm"}
NOT_OWN = {"vendor", "node_modules"}
APPLIES = {
    "web": "the repository has pages or views",
    "js": "it holds JavaScript or TypeScript",
    "rust": "it holds Rust",
    "python": "it holds Python",
    "shell": "it holds shell scripts",
    "web or plugin": "it has pages, views or a plugin's core",
    "plugin": "it is a plugin",
}
PLUGIN_FILE = "tehas-plugin.json"  # a plugin's manifest, at the root
PLUGIN_RULES = {"R11", "R12", "R13", "R14"}  # in a plugin, these read src/ only
AGENTS_FILE = "AGENTS.md"
AGENTS_NAMES = re.compile(r"tehas-standard ((?:v|std)[0-9]+(?:\.[0-9]+)?)")

# Where a repository pins a toolchain exactly: (toolchain, the tracked
# files, as globs, the regular expression whose group 1 is the version).
# Generic conventions, none of them one repository's; a pin elsewhere is
# not seen, and the summary says so.
WORKFLOWS = (".github/workflows/*.yml", ".github/workflows/*.yaml")
VERSIONS_FILES = ("versions.env", "*/versions.env")
PINS = (
    ("rust", ("rust-toolchain.toml", "rust-toolchain"), r"^\s*channel\s*=\s*[\"']([^\"']*)[\"']"),
    ("rust", VERSIONS_FILES, r"^\s*(?:export\s+)?RUST_VERSION=[\"']?([^\"'\s#]*)"),
    ("rust", WORKFLOWS, r"^\s*RUST_VERSION\s*:\s*[\"']?([^\"'\s#]*)"),
    ("typescript", VERSIONS_FILES, r"^\s*(?:export\s+)?TSC_VERSION=[\"']?([^\"'\s#]*)"),
    ("typescript", WORKFLOWS, r"^\s*TSC_VERSION\s*:\s*[\"']?([^\"'\s#]*)"),
    ("typescript", WORKFLOWS, r"\btypescript@([0-9][^\s\"'`]*)"),
    ("typescript", ("package.json",), r"^\s*\"typescript\"\s*:\s*\"([^\"]*)\""),
)
EXACT = re.compile(r"([0-9]+)\.[0-9]+(\.[0-9]+)?([-+][0-9A-Za-z.-]+)?")

class ConfigError(Exception):
    pass


class Unreadable(ConfigError):
    """A pointer file that is there but says nothing this script can read:
    not UTF-8, not TOML, or a value that is no standard. At the head it is
    refused like any ConfigError; at the base it leads to the repair path."""


def git_bytes(*args, cwd="."):
    r = subprocess.run(["git", *args], cwd=cwd, capture_output=True)
    if r.returncode != 0:
        raise ConfigError(f"git {' '.join(args)}: {r.stderr.decode('utf-8', 'replace').strip() or 'failed'}")
    return r.stdout


def git(*args, cwd="."):
    # surrogateescape: a path that is not UTF-8 still names its file
    return git_bytes(*args, cwd=cwd).decode("utf-8", "surrogateescape")


def decoded(data, name):
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        raise Unreadable(f"{name}: not UTF-8")


def glob_re(pattern):
    """A path glob as a regex: `**` crosses directories, `*` does not."""
    out, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out += "(?:.*/)?"
            i += 3
        elif pattern.startswith("**", i):
            out += ".*"
            i += 2
        elif pattern[i] == "*":
            out += "[^/]*"
            i += 1
        elif pattern[i] == "?":
            out += "[^/]"
            i += 1
        else:
            out += re.escape(pattern[i])
            i += 1
    return re.compile(out + r"\Z")


def matches_any(path, globs):
    return any(g.match(path) for g in globs)


def parse(text, where, level=ENFORCED, defs=None):
    """The configuration, every problem at once. A check's rule is one of
    the rules of `level`, the standard the checks run at. `defs` are the
    libraries' checks by id ({id: (definition, library)}): a check of the
    same id takes its definition from there and may not set it itself."""
    last = RULES[major(level)]
    try:
        doc = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise ConfigError(f"{where}: {e}")
    problems = []
    for c in doc.get("check", []) if isinstance(doc.get("check"), list) else []:
        if isinstance(c, dict) and "binding" in c and not (defs and c.get("id") in defs):
            problems.append(f"{where}: check {c.get('id')!s}: binding is a library's key, the day its check "
                            f"starts to fail; a repository's own check binds at once")
    if defs and isinstance(doc.get("check"), list):
        merged = []
        for c in doc["check"]:
            if isinstance(c, dict) and isinstance(c.get("id"), str) and c["id"] in defs:
                definition, lib = defs[c["id"]]
                for k in sorted(DEFINED_BY_LIBRARY & c.keys()):
                    problems.append(f"{where}: check {c['id']}: {k} is defined by the standard's library {lib}; "
                                    f"leave it out, or give the check an id of its own")
                c = {**definition, **{k: v for k, v in c.items() if k not in DEFINED_BY_LIBRARY}}
            merged.append(c)
        doc["check"] = merged
    for k in doc:
        if k not in TOP_KEYS:
            problems.append(f"{where}: unknown key {k!r}")
    if doc.get("version") != 1:
        problems.append(f"{where}: version must be 1")
    seen = set()
    for kind, keys, required in (("check", CHECK_KEYS, CHECK_REQUIRED), ("report", REPORT_KEYS, REPORT_REQUIRED)):
        entries = doc.get(kind, [])
        if not isinstance(entries, list):
            problems.append(f"{where}: {kind} must be an array of tables ([[{kind}]])")
            continue
        for n, c in enumerate(entries, 1):
            name = f"{where}: {kind} {c.get('id', n)!s}"
            for k in c:
                if k not in keys:
                    problems.append(f"{name}: unknown key {k!r}")
            for k in sorted(required - c.keys()):
                problems.append(f"{name}: {k} is missing")
            cid = c.get("id")
            if isinstance(cid, str):
                if cid in seen:
                    problems.append(f"{name}: the id is used twice")
                seen.add(cid)
            if "rule" in c:
                m = RULE.fullmatch(c["rule"]) if isinstance(c["rule"], str) else None
                if not m:
                    problems.append(f"{name}: rule must be one of R1 to R{last}")
                elif int(m.group(1)) > last:
                    problems.append(f"{name}: rule must be one of R1 to R{last}; {c['rule']} is not a rule of {level}")
            std = c.get("standard")
            if ("pattern" in c) == ("standard" in c):
                problems.append(f"{name}: name exactly one of pattern and standard")
            if std is not None:
                if not isinstance(std, str) or std not in STANDARD_PATTERNS:
                    problems.append(f"{name}: standard must be one of {', '.join(sorted(STANDARD_PATTERNS))}")
                else:
                    for k in sorted(FIXED_BY_STANDARD & c.keys()):
                        problems.append(f"{name}: {k} is fixed by the standard {std}; leave it out")
                    takes_only = STANDARD_PATTERNS[std].get("only", False)
                    if takes_only and not c.get("only"):
                        problems.append(f"{name}: the standard {std} needs only, the list of what may be used")
                    if not takes_only:
                        for k in ("only", "never"):
                            if k in c:
                                problems.append(f"{name}: {k} is for the standards that take a list ({', '.join(sorted(s for s, d in STANDARD_PATTERNS.items() if d.get('only')))})")
            elif "only" in c or "never" in c:
                problems.append(f"{name}: only and never need a standard")
            for k in ("files", "allowed", "only", "never"):
                v = c.get(k, [])
                if not (isinstance(v, list) and all(isinstance(x, str) and x for x in v)):
                    problems.append(f"{name}: {k} must be a list of non-empty strings")
            if kind == "check" and "files" in c and not c["files"]:
                problems.append(f"{name}: files must name at least one glob")
            if "max" in c and not (isinstance(c["max"], int) and not isinstance(c["max"], bool) and c["max"] >= 0):
                problems.append(f"{name}: max must be a whole number, 0 or more")
            if "top" in c and not (isinstance(c["top"], int) and c["top"] > 0):
                problems.append(f"{name}: top must be a whole number above 0")
            if c.get("mode", "lines") not in MODES:
                problems.append(f"{name}: mode must be one of {', '.join(sorted(MODES))}")
            for k in ("pattern", "start", "end"):
                if k in c:
                    try:
                        re.compile(c[k])
                    except (re.error, TypeError) as e:
                        problems.append(f"{name}: {k}: {e}")
            if c.get("mode") == "spans":
                for k in ("start", "end"):
                    if k not in c:
                        problems.append(f"{name}: mode spans needs {k}")
            elif "start" in c or "end" in c:
                problems.append(f"{name}: start and end are for mode spans")
            for k in ("what", "why", "comment"):
                if k in c and not isinstance(c[k], str):
                    problems.append(f"{name}: {k} must be text")
    if problems:
        raise ConfigError("\n".join(problems))
    return doc


def scope(entry, known=CHECK_KEYS):
    """What decides a check's count (or a report's list), with the defaults
    written out, so a key left out and the same key at its default compare
    equal."""
    keys = (known - NOT_SCOPE) | (entry.keys() - NOT_SCOPE)
    return {k: entry.get(k, SCOPE_DEFAULTS.get(k)) for k in sorted(keys)}


def rescoped(entry, base, known=CHECK_KEYS):
    """The scope keys that differ between a check (or a report) and its base."""
    a, b = scope(entry, known), scope(base, known)
    return [k for k in sorted(a.keys() | b.keys()) if a.get(k) != b.get(k)]


def units(text, entry):
    """(line number, text) for each line, or for each span."""
    comment = entry.get("comment")
    lines = text.split("\n")
    keep = [(n, l) for n, l in enumerate(lines, 1) if not (comment and l.lstrip().startswith(comment))]
    if entry.get("mode", "lines") == "lines":
        yield from keep
        return
    opens, closes = re.compile(entry["start"]), re.compile(entry["end"])
    first, acc = None, []
    for n, l in keep:
        if first is None:
            m = opens.search(l)
            if not m:
                continue
            first, acc, l = n, [], l[m.start():]
        e = closes.search(l)
        acc.append(l[: e.start()] if e else l)
        if e:
            yield first, " ".join(acc)
            first = None


# The standard patterns (see the module's docstring). This is the one
# place the script knows a language. Each is a function of a file's path,
# its text and the check, giving (line number, text) for each place counted.
#
# `Value` is serde_json's untyped document (`serde_json::Value` included).
# A path into it (`Value::Null`) is a use, not a type, so it is not counted.
VALUE = re.compile(r"\bValue\b(?!\s*::)")
PUB = r"pub(\s*\([^)]*\))?\s+"
ATTRS = r"(#\[[^\]]*\]\s*)*"


# Matched in place (`.match(text, i)`), never on a slice, so a long file
# is read once.
RAW_STRING = re.compile(r'b?r(#*)"')
CHAR_LITERAL = re.compile(r"'(\\.[^']*|[^\\'])'")

def rust_code(text):
    """The text with comments removed and the insides of string and character
    literals blanked, line breaks kept: what the Rust standards read, so a
    brace, a path or a `Value` in a comment or a string counts for nothing."""
    out, i, n = [], 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
        elif text.startswith("/*", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif text.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    if text[i] == "\n":
                        out.append("\n")
                    i += 1
        elif (m := RAW_STRING.match(text, i)) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            close = '"' + m.group(1)
            j = text.find(close, m.end())
            j = n if j < 0 else j
            out.append('""' + "\n" * text.count("\n", i, j))
            i = j + len(close)
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append('""' + "\n" * text.count("\n", i, j))
            i = j + 1
        elif c == "'" and (m := CHAR_LITERAL.match(text, i)):
            out.append("''")
            i = m.end()
        else:
            out.append(c)
            i += 1
    return "".join(out).split("\n")


def closing(lines, n, opener):
    """From line index n, the text up to and including the first `;` or
    `{`/`}`-balanced end at bracket depth 0, or the matching close of
    `opener`: (last line index, joined text)."""
    depth, acc = 0, []
    for k in range(n, len(lines)):
        acc.append(lines[k])
        for ch in lines[k]:
            if ch in "([{":
                depth += 1
            elif ch in ")]}":
                depth -= 1
                if opener and depth == 0:
                    return k, " ".join(acc)
            elif ch == ";" and depth == 0 and not opener:
                return k, " ".join(acc)
    return len(lines) - 1, " ".join(acc)


SIG_START = re.compile(rf"(?:^\s*|[{{;}}]\s*){ATTRS}({PUB})?((default|const|async|unsafe|extern(\s+\"[^\"]*\")?)\s+)*fn\s+\w+")


def rust_untyped_signature(path, text, entry, read=None):
    """A function signature naming Value: from `fn` to its body's `{` or its
    `;`, whichever comes first outside brackets and generics, across lines;
    every function on a line."""
    lines, hits = rust_code(text), []
    k, pos = 0, 0
    while k < len(lines):
        m = SIG_START.search(lines[k], pos)
        if not m:
            k, pos = k + 1, 0
            continue
        first, sig, depth, angle, done = k, [], 0, 0, False
        col = m.start() + len(lines[k][m.start():]) - len(lines[k][m.start():].lstrip("{;} \t"))
        rest, at = lines[k][col:], col
        while not done:
            prev = ""
            for j, ch in enumerate(rest):
                if ch in "([":
                    depth += 1
                elif ch in ")]":
                    depth -= 1
                elif ch == "<":
                    angle += 1
                elif ch == ">" and prev not in "-=" and angle:
                    angle -= 1
                elif ch in "{;" and depth == 0 and angle == 0:
                    done, pos = True, at + j     # the next fn may follow it
                    break
                sig.append(ch)
                prev = ch
            sig.append(" ")
            if not done:
                k, at = k + 1, 0
                if k >= len(lines):
                    break
                rest = lines[k]
        if VALUE.search("".join(sig)) and (not hits or hits[-1][0] != first + 1):
            hits.append((first + 1, lines[first].strip()))
        if not done:
            break
    return hits


def statement(lines, k, col=0, stops=";{", generics=False):
    """From line k, column col: the text to the first character of `stops`
    outside brackets (and, for a type, outside `<...>`), across lines:
    (that character or "", the text)."""
    depth, angle, acc, prev = 0, 0, [], ""
    for i in range(k, len(lines)):
        line = lines[i][col:] if i == k else lines[i]
        for ch in line:
            if ch in "([" or (ch == "{" and "{" not in stops):
                depth += 1
            elif ch in ")]" or (ch == "}" and "}" not in stops):
                if depth == 0 and angle == 0 and ch in stops:
                    return ch, "".join(acc)
                depth -= 1
            elif generics and ch == "<":
                angle += 1
            elif generics and ch == ">" and prev not in "-=" and angle:
                angle -= 1
            elif ch in stops and depth == 0 and angle == 0:
                return ch, "".join(acc)
            acc.append(ch)
            prev = ch
        acc.append(" ")
    return "", "".join(acc)


PUB_FIELD = re.compile(rf"(?:^\s*|[{{,(]\s*){ATTRS}{PUB}(r#)?[a-z_]\w*\s*:")
ENUM_OPEN = re.compile(rf"^\s*{ATTRS}({PUB})?enum\s+\w+")
STRUCT_OPEN = re.compile(rf"^\s*{ATTRS}({PUB})?struct\s+\w+")
TYPE_ALIAS = re.compile(rf"^\s*{ATTRS}({PUB})?type\s+\w+")
VARIANT = re.compile(rf"^\s*{ATTRS}[A-Z]\w*\s*(?P<open>[({{])")


def rust_untyped_field(path, text, entry, read=None):
    """Value held where it can cross a seam: a pub or pub(...) field, an
    enum's tuple or struct variant (always public), a tuple struct or newtype
    (its field private or not), a type alias; each across lines."""
    lines, hits = rust_code(text), set()
    depth, enums, pending = 0, [], False   # enums: the depth of each enum body
    for k, line in enumerate(lines):
        for m in PUB_FIELD.finditer(line):
            # the field's own type: to the `,`, `}` or `)` that ends it
            _, ty = statement(lines, k, m.end(), ",})", generics=True)
            if VALUE.search(ty):
                hits.add(k + 1)
        if STRUCT_OPEN.match(line):
            end, whole = statement(lines, k)
            if end == ";" and VALUE.search(whole):    # a tuple struct
                hits.add(k + 1)
        if TYPE_ALIAS.match(line):
            _, whole = statement(lines, k, 0, ";")
            if "=" in whole and VALUE.search(whole.split("=", 1)[1]):
                hits.add(k + 1)
        if enums and depth == enums[-1] and (m := VARIANT.match(line)):
            _, whole = closing(lines, k, m.group("open"))
            if VALUE.search(whole):
                hits.add(k + 1)
        if ENUM_OPEN.match(line):
            pending = True
        for ch in line:
            if ch == "{":
                depth += 1
                if pending:
                    enums.append(depth)
                    pending = False
            elif ch == "}":
                if enums and depth == enums[-1]:
                    enums.pop()
                depth -= 1
            elif ch == ";":
                pending = False
    return [(n, lines[n - 1].strip()) for n in sorted(hits)]


PUBLIC_ITEM = re.compile(
    rf"^\s*{ATTRS}{PUB}((default|async|const|unsafe|extern(\s+\"[^\"]*\")?)\s+)*"
    r"(fn|struct|enum|union|trait|type|const|static|mod|use|macro|extern\s+crate)\b"
    r"|^\s*#\[macro_export\b")


def rust_public_item(path, text, entry, read=None):
    """A public item: `pub` and `pub(...)` (crate-visible counts, as it is
    reachable from every module), re-exports and exported macros included."""
    return [(n, l.strip()) for n, l in enumerate(rust_code(text), 1) if PUBLIC_ITEM.search(l)]


def under(path, prefixes):
    return any(path == p or path.startswith(p + "::") for p in prefixes)


def rust_crate(path, read=None):
    """(the crate's own name as code writes it, the file's module path from
    its crate root). The root is the last `src/`; else the last `tests/`,
    `examples/` or `benches/`, where each file, or each directory's main.rs,
    is a crate of its own. `lib.rs`, `main.rs` and `mod.rs` name their
    directory. The name is the package's, from the crate's Cargo.toml when
    it can be read, else its directory's."""
    parts_all = path.split("/")
    roots = [i for i, x in enumerate(parts_all[:-1]) if x == "src"]
    if not roots:
        roots = [i for i, x in enumerate(parts_all[:-1]) if x in ("tests", "examples", "benches")]
    if not roots:
        return "", [x for x in parts_all[1:]][:-1]
    i = roots[-1]
    crate_dir, rel = parts_all[:i], parts_all[i + 1:]
    if parts_all[i] != "src":
        rel = [] if len(rel) == 1 else rel[1:]
    else:
        rel = rel
    if rel and rel[-1].endswith(".rs"):
        rel = rel[:-1] + [rel[-1][:-3]]
    if rel and rel[-1] in ("lib", "main", "mod"):
        rel = rel[:-1]
    name = crate_dir[-1] if crate_dir else ""
    if read is not None:
        toml_text = read("/".join(crate_dir + ["Cargo.toml"]))
        if toml_text:
            try:
                pkg = tomllib.loads(toml_text).get("package", {})
                if isinstance(pkg, dict) and isinstance(pkg.get("name"), str):
                    name = pkg["name"]
            except tomllib.TOMLDecodeError:
                pass
    return name.replace("-", "_"), rel


def use_paths(tree):
    """The full paths a `use` tree names: `a::{b, c::{d, e as f}, self}` is
    a::b, a::c::d, a::c::e and a. A glob names the module it is in."""
    tree = re.sub(r"\s+", "", re.sub(r"\s+as\s+[A-Za-z_]\w*", "", tree.replace("r#", "")))
    out = []

    def walk(prefix, s, i):
        while i < len(s):
            m = re.match(r"(::)?((?:\$?[A-Za-z_]\w*|\*)(?:::(?:[A-Za-z_]\w*|\*))*)?(::)?", s[i:])
            segs = [x for x in (m.group(2) or "").split("::") if x]
            i += m.end()
            if i < len(s) and s[i] == "{":
                i = walk(prefix + segs, s, i + 1)
            elif segs:
                path = prefix + segs
                if path[-1] in ("self", "*"):
                    path = path[:-1]
                out.append(path)
            if i < len(s) and s[i] == ",":
                i += 1
            elif i < len(s) and s[i] == "}":
                return i + 1
            elif i < len(s) and not m.end():
                i += 1            # a character no tree has: skip it
        return i

    walk([], tree, 0)
    return out


RUST_PATH = re.compile(r"(?<![\w$])(\$crate|crate|self|super)((?:\s*::\s*super)*)\s*::\s*(\*|\{|[A-Za-z_]\w*(?:\s*::\s*[A-Za-z_]\w*)*)")
RUST_MOD = re.compile(rf"^\s*{ATTRS}({PUB})?mod\s+(r#)?(?P<name>[a-z_]\w*)\s*;")
RUST_INLINE_MOD = re.compile(rf"^\s*{ATTRS}({PUB})?mod\s+(r#)?(?P<name>[a-z_]\w*)\s*\{{")
RUST_USE = re.compile(rf"(?:^\s*|[{{;}}]\s*){ATTRS}({PUB})?use\s+")
ROOT = "crate"


def resolve(path, here, children, own):
    """A path as a module path from the crate root (`[]` for the root
    itself), or None for another crate."""
    if not path:
        return None
    head, rest = path[0], path[1:]
    if head in ("crate", "$crate") or (own and head == own):
        return rest
    if head in ("self", "super"):
        base = list(here)
        while path and path[0] in ("self", "super"):
            if path[0] == "super":
                base = base[:-1]
            path = path[1:]
        return base + path
    if head in children:
        return list(here) + path
    return None


def rust_inward(path, text, entry, read=None):
    """The modules a file reaches, as an allowlist. The crate root itself
    (`use crate::*`, `use super::*` from a top module) is `crate` in `only`."""
    own, top = rust_crate(path, read)
    keep = list(enumerate(rust_code(text), 1))
    children = {m.group("name") for _, l in keep if (m := RUST_MOD.match(l))}
    only, never = entry["only"], entry.get("never", [])
    inside, stack, depth = {}, [], 0
    for n, l in keep:
        inside[n] = [name for name, _ in stack]
        m = RUST_INLINE_MOD.match(l)
        before = depth
        for ch in l:
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                while stack and depth < stack[-1][1]:
                    stack.pop()
        if m and depth > before:
            stack.append((m.group("name"), before + 1))
    hits, i = [], 0
    while i < len(keep):
        n, l = keep[i]
        here = top + inside.get(n, [])
        reached, rest = [], l
        u = RUST_USE.search(l)
        if u:
            acc, rest = [l[u.end():]], l[:u.start()]
            while ";" not in acc[-1] and i + 1 < len(keep):
                i += 1
                acc.append(keep[i][1])
            tree, _, after = " ".join(x.strip() for x in acc).partition(";")
            rest += " " + after
            for p in use_paths(tree):
                r = resolve(p, here, children, own)
                if r is not None:
                    reached.append(r)
        m = RUST_MOD.match(l)
        if m:
            reached.append(here + [m.group("name")])
        for m in RUST_PATH.finditer(rest):
            head = [m.group(1)] + re.findall(r"super", m.group(2))
            if m.group(3) == "{":
                _, tree = statement([rest], 0, m.end(), "}")
                paths = [head + p for p in use_paths(tree)] or [head]
            else:
                paths = [head + [x for x in re.split(r"\s*::\s*", m.group(3)) if x != "*"]]
            for p in paths:
                r = resolve(p, here, children, own)
                if r is not None:
                    reached.append(r)
        names = ["::".join(x) or ROOT for x in reached]
        if any(not under(r, only) or under(r, never) for r in names):
            hits.append((n, l.strip()))
        i += 1
    return hits


def js_code(text):
    """JavaScript with `//` comments and non-JSDoc `/* */` comments removed,
    strings and template literals kept as written, line breaks kept. A JSDoc
    comment stays: its type imports are dependencies too."""
    out, i, n = [], 0, len(text)
    while i < n:
        c = text[i]
        if c in "\"'`":
            j = i + 1
            while j < n and text[j] != c and not (c != "`" and text[j] == "\n"):
                j += 2 if text[j] == "\\" else 1
            out.append(text[i:j + 1])
            i = j + 1
        elif text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
        elif text.startswith("/*", i) and not text.startswith("/**", i):
            j = text.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append("\n" * text.count("\n", i, j))
            i = j
        else:
            out.append(c)
            i += 1
    return "".join(out)


JS_SPEC = r"""(?:"(\.{1,2}(?:/[^"]*)?)"|'(\.{1,2}(?:/[^']*)?)'|`(\.{1,2}(?:/[^`]*)?)`)"""
JS_IMPORT = re.compile(rf"\bfrom\s*{JS_SPEC}|\bimport\s*\(?\s*{JS_SPEC}|\brequire\s*\(\s*{JS_SPEC}")


def js_inward(path, text, entry, read=None):
    """The files a JavaScript module imports, as an allowlist of repository
    globs: `from`, `import`, `import()`, `require()` and `export ... from`
    with a relative specifier, a JSDoc type import included. A computed
    specifier (`${...}`) is judged by the directory before it. An absolute
    specifier names a served path, not a file, and is not resolved."""
    lines = js_code(text).split("\n")
    shown = text.split("\n")
    only = [glob_re(g) for g in entry["only"]]
    never = [glob_re(g) for g in entry.get("never", [])]
    here = posixpath.dirname(path)
    hits = []
    for n, l in enumerate(lines, 1):
        seen = l + (" " + lines[n] if re.search(r"\b(from|import|require\s*\()\s*$", l) and n < len(lines) else "")
        for m in JS_IMPORT.finditer(seen):
            spec = next(g for g in m.groups() if g is not None)
            if "${" in spec:
                spec = spec.split("${", 1)[0].rsplit("/", 1)[0] + "/*"
            target = posixpath.normpath(posixpath.join(here, spec))
            ok = matches_any(target, only) or matches_any(target + "/", only)
            if not ok or matches_any(target, never):
                hits.append((n, shown[n - 1] if n <= len(shown) else l))
                break
    return hits


def cargo_deps(path, text, entry, read=None):
    """A Cargo.toml's dependencies, as an allowlist of package names. A
    workspace-inherited dependency is judged by its key."""
    try:
        doc = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise ConfigError(f"{path}: {e}")
    table = lambda d, k: d.get(k) if isinstance(d.get(k), dict) else {}
    tables = [table(doc, "dependencies"), table(doc, "build-dependencies")]
    for t in table(doc, "target").values():
        if isinstance(t, dict):
            tables += [table(t, "dependencies"), table(t, "build-dependencies")]
    only = [glob_re(g) for g in entry["only"]]
    never = [glob_re(g) for g in entry.get("never", [])]
    lines = text.split("\n")
    hits = []
    for t in tables:
        for key, spec in t.items():
            name = spec.get("package", key) if isinstance(spec, dict) else key
            if not isinstance(name, str) or (matches_any(name, only) and not matches_any(name, never)):
                continue
            k = re.escape(key)
            n = next((i for i, l in enumerate(lines, 1)
                      if re.match(rf"""^\s*["']?{k}["']?\s*(\.|=)""", l) or re.match(rf"""^\s*\[.*dependencies\.["']?{k}["']?\]""", l)), 0)
            hits.append((n, lines[n - 1] if n else key))
    return hits


def js_property_test(path, text, entry, read=None, files=()):
    """A model or pure module that no test names (std5 R13,
    `model-property-test`): one place, at its first line, unless a file
    matching the check's `only` globs (the test files) names the module's
    file name and imports the pinned property-based testing library,
    fast-check: by its package name, or by a specifier naming a vendored
    copy or a wrapper of it (`./fast_check.mjs`)."""
    tests = [glob_re(g) for g in entry["only"]]
    name = posixpath.basename(path)
    stem = name.split(".")[0]
    for f in files:
        if f == path or not matches_any(f, tests):
            continue
        t = read(f) if read else None
        if t and re.search(r"""(from|import|require\s*\()\s*\(?\s*["'][^"']*fast[-_]check[^"']*["']""", t) and (name in t or re.search(rf"\b{re.escape(stem)}\.(model|pure)\b", t)):
            return []
    return [(1, text.split("\n", 1)[0])]


STANDARD_PATTERNS = {
    "rust-untyped-signature": {"count": rust_untyped_signature},
    "rust-untyped-field": {"count": rust_untyped_field},
    "rust-public-item": {"count": rust_public_item},
    "rust-inward": {"count": rust_inward, "only": True},
    "js-inward": {"count": js_inward, "only": True},
    "cargo-deps": {"count": cargo_deps, "only": True},
    "js-property-test": {"count": js_property_test, "only": True, "files": True},
}


def count(entry, files, read):
    """The places `entry` matches outside its allowed files."""
    std = STANDARD_PATTERNS.get(entry.get("standard"))
    by_list = std["count"] if std else None
    pattern = None if by_list else re.compile(entry["pattern"])
    include = [glob_re(g) for g in entry["files"]]
    allowed = [glob_re(g) for g in entry.get("allowed", [])]
    hits = []
    for path in files:
        if not matches_any(path, include) or matches_any(path, allowed):
            continue
        text = read(path)
        if text is None:
            continue
        if by_list:
            # shown as written, not as the standard read it
            lines = text.split("\n")
            found = by_list(path, text, entry, read, files) if std.get("files") else by_list(path, text, entry, read)
            hits += [(path, n, shown((lines[n - 1] if 0 < n <= len(lines) else line).strip()))
                     for n, line in found]
            continue
        for n, line in units(text, entry):
            if pattern.search(line):
                hits.append((path, n, shown(line.strip())))
    return hits




def tracked(root):
    return [p for p in git("ls-files", "-z", cwd=root).split("\0") if p]


def text_of(path, name):
    """The UTF-8 text of the regular file at `path` (through a symlink), or
    ConfigError naming `name`: gone, a directory, another kind of file, or
    not UTF-8."""
    if os.path.isdir(path):
        raise ConfigError(f"{name}: a directory, not a file")
    if not os.path.isfile(path):
        raise ConfigError(f"{name}: not a regular file")
    with open(path, "rb") as f:
        return decoded(f.read(), name)


def reader(root):
    """What the checks count in: a tracked file's text, or None when there is
    no file to read (gone, a directory). A byte that is not UTF-8 is kept as
    a surrogate (surrogateescape), so a file is always counted: one bad byte
    must not hide the matches around it. A file that begins with a UTF-16
    byte order mark is read as UTF-16, as a browser reads it, so its text
    is not hidden between NUL bytes. A file that is there but cannot be
    read (its permissions, say) is a ConfigError, never "no text".

    A symlink is not followed, at the path or on the way to it: its target,
    when it is tracked, is counted where it lives, once, and a target outside
    the repository is not read. A dangling link and a link loop (ELOOP) are
    no file, like a directory."""
    linked = {"": False}

    def under_link(directory):
        if directory not in linked:
            linked[directory] = (under_link(posixpath.dirname(directory))
                                 or os.path.islink(os.path.join(root, directory)))
        return linked[directory]

    def cannot(path, e):
        # a directory on the way that cannot be searched, say: the file is
        # there, so it is never counted as empty
        return ConfigError(f"{path}: tracked, but cannot be read ({e.strerror or e}); "
                           f"a file the checks cannot read is never counted as empty")

    def read(path):
        full = os.path.join(root, path)
        try:
            mode = os.lstat(full).st_mode
        except (FileNotFoundError, NotADirectoryError):
            return None
        except OSError as e:
            if e.errno == errno.ELOOP:
                return None
            raise cannot(path, e)
        if not stat.S_ISREG(mode) or under_link(posixpath.dirname(path)):
            return None
        try:
            fd = os.open(full, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0))
            with os.fdopen(fd, "rb") as f:
                data = f.read()
        except OSError as e:
            if e.errno == errno.ELOOP:    # it became a link since the lstat
                return None
            raise cannot(path, e)
        if data.startswith((b"\xff\xfe", b"\xfe\xff")):
            return data.decode("utf-16", "replace")
        return data.decode("utf-8", "surrogateescape")
    return read


def shown(line):
    """A counted line as it is printed: a byte that was not UTF-8 shows as
    U+FFFD, so printing never fails."""
    return line.encode("utf-8", "surrogateescape").decode("utf-8", "replace")


class WorkTree:
    """The head: the files under --root as they are now."""

    def __init__(self, root):
        self.root = root

    def where(self, name):
        return name

    def read(self, name):
        """The text of `name`, or None when there is no such path. A symlink,
        at the path or on the way to it, a directory and text that is not
        UTF-8 are refused, so none of them can hide the standard."""
        parts = name.split("/")
        for i in range(1, len(parts)):
            if os.path.islink(os.path.join(self.root, *parts[:i])):
                raise ConfigError(f"{name}: a symlink, or under one ({'/'.join(parts[:i])}); write the file itself")
        path = os.path.join(self.root, name)
        if os.path.islink(path):
            raise ConfigError(f"{name}: a symlink; write the file itself")
        if not os.path.lexists(path):
            return None
        return text_of(path, name)


class Commit:
    """The base: the files under --root at a commit, read by their git mode.
    Every path is relative to --root, for `ls-tree` and `show` alike."""

    def __init__(self, root, ref):
        self.root, self.ref = root, ref

    def where(self, name):
        return f"{self.ref}:{name}"

    def read(self, name):
        """The text of `name` at the commit, or None when it has no such
        path. Anything but a regular file there, or a symlinked directory on
        the way, is refused, so it can't hide the base's standard."""
        parts = name.split("/")
        for i in range(1, len(parts) + 1):
            sub = "/".join(parts[:i])
            entry = git("ls-tree", self.ref, "--", sub, cwd=self.root).strip()
            if not entry:
                return None
            mode = entry.split()[0]
            if i < len(parts) and mode == "120000":
                raise ConfigError(f"{self.where(sub)}: a symlink")
            if i < len(parts) and mode != "040000":
                return None
        if mode not in ("100644", "100755"):
            raise ConfigError(f"{self.where(name)}: not a regular file (mode {mode})")
        return decoded(git_bytes("show", f"{self.ref}:./{name}", cwd=self.root), self.where(name))


def run(root, config_path, base, summary, notes=(), level=ENFORCED, platform=None,
        defs=None, base_config=None, base_defs=None, profiles=(), pin_name=STANDARD_FILE, named=None):
    """The checks of `config_path` at `level`, the standard they run at,
    merged with the libraries' `defs`. The base's are `base_config` (the
    same path when not given) with `base_defs` (the head's when None).
    AGENTS.md names the pointer's `named` version: the line, where `level`
    is the stamp the pointer records."""
    with open(os.path.join(root, config_path), encoding="utf-8") as f:
        text = f.read()
    doc = parse(text, config_path, level, defs)
    used = {defs[c["id"]][1] for c in doc.get("check", []) if defs and c["id"] in defs}
    for p in profiles:
        if f"{LIBRARY_DIR}/{p}.toml" not in used:
            raise ConfigError(f"{pin_name}: [checks] profiles names {p}, and no check uses it; "
                              f"vendor and pin only the libraries the repository uses")
    files = tracked(root)
    read = reader(root)
    failures, rows, notes = [], [], list(notes)
    plugin = PLUGIN_FILE in files
    own_src = [p for p in files if p.startswith("src/")]

    def files_of(entry):
        # In a plugin, R11 to R14 read src/; dist/ is the host's to vet.
        return own_src if plugin and entry.get("rule") in PLUGIN_RULES else files

    base_checks = None
    base_reports = None
    if base:
        base_config = base_config or config_path
        base_text = Commit(root, base).read(base_config)
        if base_text is None:
            notes.append(f"The base {base} has no {base_config}; nothing to compare with.")
        else:
            base_doc = parse(base_text, f"{base}:{base_config}", level, defs if base_defs is None else base_defs)
            base_checks = {c["id"]: c for c in base_doc.get("check", [])}
            base_reports = {r["id"]: r for r in base_doc.get("report", [])}

    today = datetime.datetime.now(datetime.timezone.utc).date().isoformat()
    for c in doc.get("check", []):
        hits = count(c, files_of(c), read)
        now, limit = len(hits), c["max"]
        state = "holds"
        # a library check with a binding day later than today warns first:
        # its count is shown, and it fails from that day
        grace = c.get("binding", "") > today
        said = []
        if now > limit:
            state = "rose"
            said.append(f"{c['id']} ({c['rule']}): {now} places, {limit} allowed. {c['what']}.")
            for path, n, line in hits[:SHOWN]:
                said.append(f"    {path}:{n}: {line[:160]}")
            if len(hits) > SHOWN:
                said.append(f"    and {len(hits) - SHOWN} more")
        elif now < limit:
            state = "fell"
            said.append(f"{c['id']} ({c['rule']}): {now} places, fewer than {limit}. Set max = {now} in {config_path}, so it cannot rise again.")
        if said and grace:
            state += f", binding {c['binding']}"
            notes.append(f"Warning: {said[0]} The library's check binds from {c['binding']}; until then this "
                         f"does not fail.")
        else:
            failures += said
        if limit > 0 and not c.get("why", "").strip():
            state = "no why"
            failures.append(f"{c['id']} ({c['rule']}): max is {limit} with no why. Write in its why why the count is not 0 yet, and the step that lowers it.")
        if base_checks is not None and c["id"] in base_checks:
            b = base_checks[c["id"]]
            same_why = c.get("why", "").strip() == b.get("why", "").strip()
            if limit > b["max"] and same_why:
                state = "raised"
                failures.append(f"{c['id']} ({c['rule']}): max raised from {b['max']} to {limit} without a new why. Write the reason in its why, or keep the count down.")
            changed = rescoped(c, b)
            # A rescope explains itself even at max 0, where "no why" does not apply.
            if changed and (same_why or not c.get("why", "").strip()):
                state = "rescoped"
                failures.append(f"{c['id']} ({c['rule']}): {', '.join(changed)} changed from the base without a new why. Write in its why what the new scope counts and why, or keep the base's.")
        rows.append((c["id"], c["rule"], str(base_checks[c["id"]]["max"]) if base_checks and c["id"] in base_checks else "", str(limit), str(now), state))

    if base_checks is not None:
        here = {c["id"] for c in doc.get("check", [])}
        for cid, b in base_checks.items():
            if cid not in here:
                failures.append(f"{cid} ({b['rule']}): the check is in the base and gone here. Keep it; a departure is a raised max with its why.")

    if base_reports is not None:
        # A report is judged in review, not counted against a max, but what
        # it lists is still a measure: dropping or narrowing it is written.
        here = {r["id"]: r for r in doc.get("report", [])}
        for rid, b in base_reports.items():
            if rid not in here:
                failures.append(f"{rid} ({b['rule']}): the report is in the base and gone here. Keep it, or write why in a new check or report.")
                continue
            r = here[rid]
            changed = rescoped(r, b, REPORT_KEYS)
            why = r.get("why", "").strip()
            if changed and (not why or why == b.get("why", "").strip()):
                failures.append(f"{rid} ({r['rule']}): {', '.join(changed)} changed from the base without a new why. Write in its why what the report now lists and why, or keep the base's.")

    for c in doc.get("check", []):
        if not in_scope(c, files_of(c)):
            said = (f"{c['id']} ({c['rule']}): its files match no tracked file it may count, so it counts nothing "
                    f"and holds at any max. Name the files it is for.")
            if rank(level) >= rank("v3"):
                failures.append(said)
            else:
                notes.append(f"Warning: {said} From v3 this fails.")
    if rank(level) >= rank("v3"):
        failures += required(doc, files, plugin, level, config_path)
        failures += agents_named(root, level, named)
        pinned, said = pins(files, read, platform)
        failures += pinned
        notes += said

    reports = []
    for r in doc.get("report", []):
        per = {}
        for path, _, _ in count(r, files_of(r), read):
            per[path] = per.get(path, 0) + 1
        top = sorted(per.items(), key=lambda kv: (-kv[1], kv[0]))[: r.get("top", 10)]
        reports.append((r, sum(per.values()), top))

    out = ["## Architecture test", ""]
    out += [n + "\n" for n in notes]
    out += ["| Check | Rule | Base max | Max | Now | |", "| --- | --- | --- | --- | --- | --- |"]
    out += [f"| `{a}` | {b} | {c} | {d} | {e} | {f} |" for a, b, c, d, e, f in rows]
    for r, total, top in reports:
        out += ["", f"**{r['id']}** ({r['rule']}, reported, not checked): {r['what']}. {total} in all."]
        out += [f"- `{p}`: {n}" for p, n in top]
    if doc.get("review"):
        out += ["", f"Review the pull request against the questions in `{doc['review']}`."]
    if failures:
        out += ["", "### What fails", "", "```"] + failures + ["```"]
    return write(out, summary, 1 if failures else 0)


def in_scope(entry, files):
    """Whether any tracked file is one `entry` reads: in its files, not in
    its allowed."""
    include = [glob_re(g) for g in entry["files"]]
    allowed = [glob_re(g) for g in entry.get("allowed", [])]
    return any(matches_any(p, include) and not matches_any(p, allowed) for p in files)


def present(files, plugin):
    """What the repository holds of its own, as the keys of APPLIES."""
    exts = set()
    for p in files:
        if NOT_OWN & set(p.split("/")[:-1]) or (plugin and p.startswith("dist/")):
            continue
        exts.add(posixpath.splitext(p)[1].lower())
    found = {lang for lang, own in LANGUAGES.items() if exts & own}
    if "js" in found or exts & PAGES:
        found.add("web")
    if plugin:
        found.add("plugin")
    if found & {"web", "plugin"}:
        found.add("web or plugin")
    return found


def required(doc, files, plugin, level, config_path):
    """The checks `level` requires where they apply, each there as a
    [[check]] under its rule. A max above 0 is the ratchet's business (its
    why); a check that is missing is a failure."""
    here = {c["id"]: c for c in doc.get("check", [])}
    found, failures = present(files, plugin), []
    for version, entries in REQUIRED.items():
        if rank(version) > rank(level):
            continue
        for cid, rule, where in entries:
            if where not in found:
                continue
            c = here.get(cid)
            if c is None:
                failures.append(f"{cid} ({rule}): required at {level}, since {APPLIES[where]}, and {config_path} "
                                f"has no such check. Add it, at today's count with a why if that is above 0.")
            elif c["rule"] != rule:
                failures.append(f"{cid} ({c['rule']}): this check is {rule}'s at {level}; write rule = \"{rule}\".")
    return failures


def agents_named(root, level, named=None):
    """AGENTS.md names the standard the repository follows, the same as
    [standard] version: the pointer's own words (`named`), which for a line
    pointer is the line even though the checks run at its recorded stamp."""
    level = named or level
    text = WorkTree(root).read(AGENTS_FILE)
    if text is None:
        return [f"{AGENTS_FILE}: missing; from v3 it names the standard first: "
                f"\"This repository follows tehas-standard {level} (`{STANDARD_FILE}`)\"."]
    m = AGENTS_NAMES.search(text)
    if not m:
        return [f"{AGENTS_FILE}: names no tehas-standard version; write "
                f"\"This repository follows tehas-standard {level} (`{STANDARD_FILE}`)\" in its first section."]
    if same_name(m.group(1)) != same_name(level):
        return [f"{AGENTS_FILE}: names tehas-standard {m.group(1)}, and {STANDARD_FILE} says {level}; "
                f"name the same version in both."]
    return []


def pins(files, read, platform):
    """Each exact pin the repository writes (PINS) against its [platform]:
    (failures, notes). A pin outside its major, or of a toolchain [platform]
    does not name, fails. A value that is no exact version (`stable`, `^7.0`)
    and a toolchain with no pin found are noted, not failed: the standard
    asks for the pin where the repository has always kept one, and a pin
    this script does not find is not compared."""
    platform = platform if isinstance(platform, dict) else {}
    failures, notes, seen = [], [], set()
    for tool, globs, pattern in PINS:
        where = [glob_re(g) for g in globs]
        regex = re.compile(pattern, re.MULTILINE)
        for path in files:
            if not matches_any(path, where):
                continue
            text = read(path)
            if text is None:
                continue
            for m in regex.finditer(text):
                n, value = text.count("\n", 0, m.start()) + 1, m.group(1)
                at = f"{path}:{n}"
                exact = EXACT.fullmatch(value)
                if not exact:
                    notes.append(f"{at}: {tool} {value!r} is not an exact version, so it is not compared with [platform].")
                    continue
                seen.add(tool)
                allowed = platform.get(tool)
                if allowed is None:
                    failures.append(f"{at}: pins {tool} {value}, and [platform] names no {tool}; "
                                    f"name it there, at a major this standard allows "
                                    f"({', '.join(sorted(PLATFORM_ALLOWED[tool]))}).")
                elif exact.group(1) != allowed.split(".")[0]:
                    failures.append(f"{at}: pins {tool} {value}, outside [platform] {tool} = \"{allowed}\".")
    for tool in sorted(set(platform) - seen):
        looked = sorted({g for t, globs, _ in PINS if t == tool for g in globs})
        notes.append(f"[platform] {tool}: no exact pin found (looked in {', '.join(looked)}), so none is compared.")
    return failures, notes


def write(out, summary, code):
    text = "\n".join(out) + "\n"
    print(text)
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(text)
    return code


def pointer(tree, history=False):
    """(the standard a tree names, its `[platform]` as written), from
    `tehas.toml` (table `[standard]`: `url`, `version`) and the old one-line
    `.tehas/coding-standard`, each read once. The standard is None when the
    tree has neither file.

    At the head (`history` false) the old file is read only for `v1`, and
    both files at once are refused. The base is history: it may hold the
    old file saying `v2` (until the move lands), or both files through a
    commit that skipped the check, so neither rule applies there, and the
    higher of the two counts."""
    found, doc = pointer_doc(tree, history)
    return found, (None if doc is None else doc.get("platform"))


def pointer_doc(tree, history=False):
    """(the standard a tree names, its pointer as parsed TOML or None); see
    pointer(). A tree's pointer is read once: the answer, or the refusal, is
    kept on the tree."""
    kept = getattr(tree, "pointer_kept", None)
    if kept is None or kept[0] != history:
        try:
            kept = (history, read_pointer(tree, history), None)
        except ConfigError as e:
            kept = (history, None, e)
        tree.pointer_kept = kept
    if kept[2] is not None:
        raise kept[2]
    return kept[1]


def read_pointer(tree, history):
    name, text = located(tree, STANDARD_FILE, history)
    old_text = tree.read(OLD_STANDARD_FILE)
    if not history and text is not None and old_text is not None:
        raise ConfigError(f"{OLD_STANDARD_FILE} and {name} are both here; keep {name} alone")
    found, doc = [], None
    if text is not None:
        doc = parse_toml(text, tree.where(name))
        found.append(standard_in_doc(doc, tree.where(name), history))
    if old_text is not None:
        old = standard_in_line(old_text, tree.where(OLD_STANDARD_FILE))
        if not history and old != "v1":
            raise ConfigError(f"{OLD_STANDARD_FILE} says {old}; move it to {STANDARD_FILE} as [standard] "
                              f"url = \"{STANDARD_URL}\", version = \"{old}\"")
        found.append(old)
    level = max(found, key=rank) if found else None
    # a pointer frozen at a named stamp (v3.1) runs at it; a date stamp and
    # a follower run at the line, the checks of its major
    if level is not None and isinstance((doc or {}).get("standard"), dict):
        stamp = doc["standard"].get("stamp")
        if isinstance(stamp, str) and STAMP_TAG.fullmatch(stamp):
            level = stamp
    return level, doc


def located(tree, name, history=False):
    """(the path, its text) of one of tehas's files: `.tehas/<name>` when it
    is there, else `<name>` at the root; (the root path, None) when neither
    is. At the head both at once are refused: one copy is the truth. The
    base is history, and its `.tehas/` copy counts."""
    dotted = f"{DOT}/{name}"
    text = tree.read(dotted)
    if text is not None:
        if not history and tree.read(name) is not None:
            raise ConfigError(f"{dotted} and {name} are both here; keep {dotted} alone")
        return dotted, text
    return name, tree.read(name)


def config_name(tree, history=False):
    """The configuration's path: `.tehas/architecture.toml` when it is there,
    else `architecture.toml`. Only its place is decided here; run() reads it."""
    dotted = f"{DOT}/{CONFIG_FILE}"
    here = tree.read(dotted) is not None
    if here and not history and tree.read(CONFIG_FILE) is not None:
        raise ConfigError(f"{dotted} and {CONFIG_FILE} are both here; keep {dotted} alone")
    return dotted if here else CONFIG_FILE


def pinned_bytes(root, path):
    """The bytes of the tracked regular file `path` as git holds it (its
    index blob, so line-ending conversion in the work tree does not change
    it), or ConfigError: not tracked, a symlink or under one, or changed in
    the work tree."""
    parts = path.split("/")
    for i in range(1, len(parts)):
        if os.path.islink(os.path.join(root, *parts[:i])):
            raise ConfigError(f"{path}: under a symlink; a vendored file is the file itself")
    entry = git("ls-files", "-s", "-z", "--", path, cwd=root).split("\0")[0].split()
    if len(entry) < 2:
        raise ConfigError(f"{path}: pinned in [sha256], and not tracked; commit the vendored file")
    if entry[0] == "120000":
        raise ConfigError(f"{path}: a symlink; a vendored file is the file itself")
    if entry[0] not in ("100644", "100755"):
        raise ConfigError(f"{path}: not a regular file (mode {entry[0]})")
    if subprocess.run(["git", "diff", "--quiet", "--", path], cwd=root).returncode != 0:
        raise ConfigError(f"{path}: changed in the work tree; a vendored file is never edited. "
                          f"Take it from the standard's tag again")
    return git_bytes("cat-file", "blob", entry[1], cwd=root)


def safe_path(path):
    """A path inside the repository, written plainly: relative, no `.` or
    `..` part, no empty part, no backslash."""
    return (isinstance(path, str) and path and not path.startswith("/") and "\\" not in path
            and all(p not in ("", ".", "..") for p in path.split("/")))


def pin_of(doc, name, found, line=None):
    """(the profiles, {path: sha256}) the pointer pins, checked, or ((), {})
    when it pins nothing. Both tables are v2.1's. A follower of `line`
    names its profiles and vendors no library: the libraries are the
    line's latest, read at each run."""
    doc = doc or {}
    if not PIN_TABLES & doc.keys():
        return (), {}
    if found is None or rank(found) < rank(PINNED_FROM):
        raise ConfigError(f"{name}: [checks] and [sha256] are {PINNED_FROM}'s; this pointer names "
                          f"{found or 'no standard'}. Raise it to {PINNED_FROM}, or take the tables out")
    checks, sums = doc.get("checks", {}), doc.get("sha256", {})
    if not isinstance(checks, dict) or not isinstance(sums, dict):
        raise ConfigError(f"{name}: [checks] and [sha256] must be tables")
    extra = sorted(set(checks) - {"profiles", "synced"})
    if extra:
        raise ConfigError(f"{name}: [checks] has keys this script does not know: {', '.join(extra)}")
    profiles = checks.get("profiles", [])
    if not (isinstance(profiles, list) and all(isinstance(p, str) and PROFILE.fullmatch(p) for p in profiles)):
        raise ConfigError(f"{name}: [checks] profiles must be a list of names such as \"rust\"")
    if len(set(profiles)) != len(profiles):
        raise ConfigError(f"{name}: [checks] profiles names a profile twice")
    synced = checks.get("synced", "2026-01-01")
    if not (isinstance(synced, str) and DATE_STAMP.fullmatch(synced)):
        raise ConfigError(f"{name}: [checks] synced must be the stamp that the pinned files were synced from, "
                          f"a date tag such as 2026-12-05; dot_tehas.py sync writes it")
    for path, digest in sums.items():
        if not safe_path(path):
            raise ConfigError(f"{name}: [sha256] {path!r}: a path in the repository, relative, with no . or .. part")
        if not (isinstance(digest, str) and SHA256.fullmatch(digest)):
            raise ConfigError(f"{name}: [sha256] {path}: the sha256 in 64 lowercase hex digits")
    if line is not None:
        vendored = sorted(path for path in sums if path.startswith(f"{LIBRARY_DIR}/"))
        if vendored:
            raise ConfigError(f"{name}: version = \"{line}\" follows the line, whose libraries are read at each "
                              f"run, and [sha256] pins {', '.join(vendored)}; take the vendored libraries out "
                              f"(dot_tehas.py sync --version {line}), or freeze with stamp = \"<date tag>\"")
        return tuple(profiles), dict(sums)
    for p in profiles:
        if f"{LIBRARY_DIR}/{p}.toml" not in sums:
            raise ConfigError(f"{name}: [checks] profiles names {p}, and [sha256] has no "
                              f"\"{LIBRARY_DIR}/{p}.toml\"; pin each library the repository uses")
    return tuple(profiles), dict(sums)


def verify_pin(root, sums, name):
    """Each pinned file is tracked, the file itself, and has its sha256."""
    for path in sorted(sums):
        got = hashlib.sha256(pinned_bytes(root, path)).hexdigest()
        if got != sums[path]:
            raise ConfigError(f"{path}: sha256 {got}, and {name} [sha256] pins {sums[path]}; the vendored copy "
                              f"is changed. Copy the file byte for byte from the standard's tag, or take a new "
                              f"version with its hashes")


def library(text, where, profile):
    """A check library's checks by id, every problem at once."""
    try:
        doc = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise ConfigError(f"{where}: {e}")
    problems = [f"{where}: unknown key {k!r}" for k in doc if k not in LIBRARY_TOP]
    if doc.get("version") != 1:
        problems.append(f"{where}: version must be 1")
    if doc.get("profile") != profile:
        problems.append(f"{where}: profile must be {profile!r}, the name of its file")
    entries = doc.get("check", [])
    if not (isinstance(entries, list) and all(isinstance(c, dict) for c in entries)):
        problems.append(f"{where}: check must be an array of tables ([[check]])")
        entries = []
    out = {}
    for n, c in enumerate(entries, 1):
        name = f"{where}: check {c.get('id', n)!s}"
        problems += [f"{name}: unknown key {k!r} (scope and counts are the repository's)"
                     for k in sorted(c.keys() - LIBRARY_KEYS)]
        problems += [f"{name}: {k} is missing" for k in sorted({"id", "rule", "what"} - c.keys())]
        if ("pattern" in c) == ("standard" in c):
            problems.append(f"{name}: name exactly one of pattern and standard")
        for k in ("pattern", "start", "end"):
            if k in c:
                try:
                    re.compile(c[k])
                except (re.error, TypeError) as e:
                    problems.append(f"{name}: {k}: {e}")
        if "binding" in c and not (isinstance(c["binding"], str) and BINDING.fullmatch(c["binding"])):
            problems.append(f"{name}: binding is the day the check starts to fail, written YYYY-MM-DD")
        cid = c.get("id")
        if isinstance(cid, str):
            if cid in out:
                problems.append(f"{name}: the id is used twice")
            out[cid] = dict(c)
    if problems:
        raise ConfigError("\n".join(problems))
    return out


def libraries_at_base(base, live=None):
    """The base's library checks, read from the base's own vendored files and
    held to the base's own pin, so a library that changes a pattern is a
    changed scope. They are never borrowed from the head: a library the base
    names that is missing, changed against its pin or not readable stops the
    run, naming the file. A base whose pointer cannot be read at all lends
    nothing: its checks are read with no library, and checks that need one
    cannot be read either."""
    try:
        _, doc = pointer_doc(base, history=True)
    except Unreadable:
        return {}
    name = base.where(located(base, STANDARD_FILE, history=True)[0])
    doc = doc or {}
    line = follows(doc)
    sums_here = doc.get("sha256", {}) if isinstance(doc.get("sha256", {}), dict) else {}
    if line is not None and not any(path.startswith(f"{LIBRARY_DIR}/") for path in sums_here):
        # a base that followed the line is read with the line's latest
        # libraries, the same the head reads: what moved is the stamp's
        checks = doc.get("checks", {})
        profiles = checks.get("profiles", []) if isinstance(checks, dict) else None
        if not (isinstance(profiles, list) and all(isinstance(p, str) and PROFILE.fullmatch(p) for p in profiles)):
            raise ConfigError(f"{name}: [checks] profiles is not a list of names; the base's checks cannot be read")
        held = live.get(line) if live is not None else None
        return libraries(held or Line(line), profiles)
    checks, sums = doc.get("checks", {}), doc.get("sha256", {})
    profiles = checks.get("profiles", []) if isinstance(checks, dict) else None
    if not (isinstance(profiles, list) and all(isinstance(p, str) and PROFILE.fullmatch(p) for p in profiles)):
        raise ConfigError(f"{name}: [checks] profiles is not a list of names; the base's checks cannot be read")
    sums = sums if isinstance(sums, dict) else {}
    for p in profiles:
        path = f"{LIBRARY_DIR}/{p}.toml"
        if base.read(path) is None:
            raise ConfigError(f"{base.where(path)}: the base names the library {p}, and it is not there; "
                              f"the base's checks cannot be read")
        got = hashlib.sha256(git_bytes("show", f"{base.ref}:./{path}", cwd=base.root)).hexdigest()
        if got != sums.get(path):
            raise ConfigError(f"{base.where(path)}: sha256 {got}, and the base's pin says {sums.get(path)}; "
                              f"the base's checks cannot be read with a library its pin does not hold")
    return libraries(base, profiles)


def libraries(tree, profiles):
    """{id: (definition, library path)} of the profiles' vendored libraries
    in `tree`. An id two libraries define is refused."""
    defs = {}
    for p in profiles:
        path = f"{LIBRARY_DIR}/{p}.toml"
        text = tree.read(path)
        if text is None:
            raise ConfigError(f"{tree.where(path)}: [checks] profiles names {p}, and its library is not here")
        for cid, c in library(text, tree.where(path), p).items():
            if cid in defs:
                raise ConfigError(f"{tree.where(path)}: check {cid} is defined by {defs[cid][1]} too; "
                                  f"an id belongs to one library")
            defs[cid] = (c, path)
    return defs


def follows(doc):
    """The line a pointer follows, or None: `version = "vN"` of a line
    from LIVING_FROM with no `stamp`. Each run resolves that line's latest
    stamp. `v2` with no stamp is the frozen v2 of history, not a follower."""
    table = (doc or {}).get("standard")
    if not isinstance(table, dict) or table.get("stamp") is not None:
        return None
    version = table.get("version")
    if isinstance(version, str) and VERSION.fullmatch(version) and "." not in version:
        version = same_name(version)
        if rank(version)[0] >= LIVING_FROM:
            return version
    return None


def cache_dir(source):
    """The cache that keeps a follower's last resolution: one bare
    repository per source, under $XDG_CACHE_HOME (or ~/.cache)."""
    home = os.environ.get("XDG_CACHE_HOME") or os.path.join(os.path.expanduser("~"), ".cache")
    key = hashlib.sha256(source.encode()).hexdigest()[:16]
    return os.path.join(home, "tehas-standard", key)


def quiet_git(*args, cwd):
    """(returncode, stdout) of git, with no prompt for credentials."""
    env = dict(os.environ, GIT_TERMINAL_PROMPT="0")
    r = subprocess.run(["git", *args], cwd=cwd, capture_output=True, env=env)
    return r.returncode, r.stdout.decode("utf-8", "replace")


class Line:
    """A line's latest stamp, read from the standard: the head tag `vN`, the
    date tag it names, and the tree of its commit. `read` maps a vendored
    library's path (`.tehas/checks/rust.toml`) to the line's own
    (`v3/checks/rust.toml`) in that tree."""

    def __init__(self, line, source=None):
        self.line = line
        self.source = source or os.environ.get(FROM_ENV) or STANDARD_URL
        self.repo = cache_dir(self.source)
        self.notes = []
        self.ref = f"refs/tehas/{line}"
        if not os.path.isdir(self.repo):
            os.makedirs(self.repo, exist_ok=True)
            quiet_git("init", "--quiet", "--bare", cwd=self.repo)
        code, _ = quiet_git("fetch", "--quiet", "--depth=1", "--no-tags", self.source,
                            f"+refs/tags/{line}:{self.ref}", cwd=self.repo)
        if code != 0:
            if quiet_git("rev-parse", "--verify", "--quiet", f"{self.ref}^{{commit}}", cwd=self.repo)[0] != 0:
                raise ConfigError(f"{line}: cannot read the line's head from {self.source}, and nothing is cached "
                                  f"at {self.repo}; a follower needs the network once, or freeze the repository "
                                  f"with stamp = \"<date tag>\" and vendored libraries (dot_tehas.py sync)")
            self.notes.append(f"Warning: {self.source} could not be reached; the checks ran at the last "
                              f"resolution of {line}, cached at {self.repo}.")
        if quiet_git("cat-file", "-t", self.ref, cwd=self.repo)[1].strip() != "tag":
            raise ConfigError(f"{line}: the head is not an annotated tag in {self.source}")
        self.commit = quiet_git("rev-parse", f"{self.ref}^{{commit}}", cwd=self.repo)[1].strip()
        subject = quiet_git("for-each-ref", "--format=%(contents:subject)", self.ref, cwd=self.repo)[1].strip()
        m = re.fullmatch(rf"tehas-standard {re.escape(line)} head at (\S+)", subject)
        if not m:
            raise ConfigError(f"{line}: the head's subject reads {subject!r}, not "
                              f"\"tehas-standard {line} head at <stamp>\"")
        self.stamp = m.group(1)

    def stamped(self, tag):
        """The commit of a stamp of this line, or None. The standard is asked
        each time; the one read before stands in only when it can't be, and
        not for a tag that the standard doesn't have."""
        ref = f"refs/tehas/stamps/{tag}"
        if quiet_git("fetch", "--quiet", "--depth=1", "--no-tags", self.source, f"+refs/tags/{tag}:{ref}", cwd=self.repo)[0] != 0:
            code, listed = quiet_git("ls-remote", self.source, f"refs/tags/{tag}", cwd=self.repo)
            if code == 0 and not listed.strip():
                return None
        subject = quiet_git("for-each-ref", "--format=%(objecttype) %(contents:subject)", ref, cwd=self.repo)[1].strip()
        if not re.fullmatch(rf"tag tehas-standard {re.escape(self.line)}(\.[0-9]+)?", subject):
            return None
        code, commit = quiet_git("rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}", cwd=self.repo)
        return commit.strip() if code == 0 and quiet_git("cat-file", "-e", f"{commit.strip()}^{{tree}}", cwd=self.repo)[0] == 0 else None

    def show(self, path):
        code, out = quiet_git("show", f"{self.commit}:{path}", cwd=self.repo)
        return out if code == 0 else None

    def read(self, path):
        if path.startswith(f"{LIBRARY_DIR}/"):
            path = f"{self.line}/checks/{path[len(LIBRARY_DIR) + 1:]}"
        return self.show(path)

    def where(self, path):
        if path.startswith(f"{LIBRARY_DIR}/"):
            path = f"{self.line}/checks/{path[len(LIBRARY_DIR) + 1:]}"
        return f"tehas-standard {self.stamp}:{path}"


def script_behind(root, sums, line):
    """A note when a vendored copy of this script differs from the one at
    the line's latest stamp: the libraries follow the line at each run,
    the script by `dot_tehas.py sync`."""
    try:
        theirs = git_bytes("show", f"{line.commit}:tools/architecture.py", cwd=line.repo)
    except ConfigError:
        theirs = None
    notes = []
    for path in sorted(sums):
        if path.endswith("/architecture.py") and theirs is not None:
            if hashlib.sha256(theirs).hexdigest() != sums[path]:
                notes.append(f"Note: {path} is not the script of {line.line}'s latest stamp ({line.stamp}); "
                             f"take it with dot_tehas.py sync --version {line.line}.")
    return notes


PINNED_FROM_TOOLS = re.compile(r"scripts/([\w-]+\.py)|prototype/(oracle/kit/[\w.-]+)")
# what a sync gives; another script of the standard's name may be the repository's own
GIVEN = re.compile(r"scripts/(architecture|api_changes)(_test)?\.py|prototype/oracle/kit(/[\w.-]+|\.sha256)")


def in_tools(path):
    """The path under the standard's tools/ of a file that it gives, or None."""
    m = PINNED_FROM_TOOLS.fullmatch(path)
    return "oracle.sha256" if path == "prototype/oracle/kit.sha256" else m and (m.group(1) or m.group(2))


def not_pinned(root, sums, commit, line):
    """Notes naming the files of the standard's that are here and not pinned."""
    here = [p for p in sorted(tracked(root)) if p not in sums and GIVEN.fullmatch(p)]
    return [f"Note: {p} has the name of a file of the standard's and is not pinned, so it was not compared."
            for p in here if quiet_git("cat-file", "-e", f"{commit}:tools/{in_tools(p)}", cwd=line.repo)[0] == 0]


def pinned_against_stamp(root, sums, synced, line):
    """Notes on whether each pinned file is the standard's own at the stamp
    `synced`, which the pointer says it was synced from. The hash alone
    stands in the same repository as the file, so a change to both would
    pass. A follower's only: a frozen repository runs without a network."""
    if not sums:
        return ["Note: no file is pinned, so none was compared with the standard's."] + not_pinned(root, sums, line.commit, line)
    not_compared = "Warning: the pinned files were not compared: "
    if synced is None:
        return [f"{not_compared}the pointer doesn't say which stamp they are from. "
                f"Take them with dot_tehas.py sync --version {line.line}."]
    commit = line.commit if synced == line.stamp else line.stamped(synced)
    if commit is None:
        return [f"{not_compared}{synced} can't be read as a stamp of {line.line} from {line.source}."]
    notes = []
    for path in sorted(sums):
        theirs = in_tools(path)
        if not theirs:
            notes.append(f"Warning: {path} is pinned, and not a file that the standard gives; it was not compared.")
            continue
        try:
            data = git_bytes("show", f"{commit}:tools/{theirs}", cwd=line.repo)
        except ConfigError:
            notes.append(f"Warning: {path} is not in {synced}, the stamp that the pointer says it is from.")
            continue
        if hashlib.sha256(data).hexdigest() != sums[path]:
            notes.append(f"Warning: {path} is not the file of {synced}, the stamp that the pointer says it is from. "
                         f"Take it with dot_tehas.py sync --version {line.line}; what must differ here "
                         f"isn't vendored, and leaves [sha256].")
    return (notes or [f"Note: the {len(sums)} pinned files are those of {synced}."]) + not_pinned(root, sums, commit, line)


def parse_toml(text, name):
    try:
        return tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise Unreadable(f"{name}: not valid TOML: {e}")


def verify_base(root, base):
    """Refuse a --base that is not a commit here: an unfetched ref, a typo, a
    shallow clone or a --root that is not a repository must never read as
    "a base with no standard"."""
    try:
        git("rev-parse", "--verify", "--quiet", f"{base}^{{commit}}", cwd=root)
    except ConfigError:
        raise ConfigError(f"--base {base}: not a commit in {root}; fetch it, or pass a ref that exists")


def stamp_of(doc):
    """The pointer's `[standard] stamp`, or None."""
    table = (doc or {}).get("standard")
    return table.get("stamp") if isinstance(table, dict) else None


def line_ok(was, found, base_doc, head_doc):
    """Whether a head at the same line as its base is no downgrade: a
    follower of the line never is, and a date stamp is not when the base
    froze at no later date."""
    if found is None or was is None or major(found) != major(was) or not living(found):
        return False
    if follows(head_doc) is not None:
        return True
    head_stamp, base_stamp = date_rank(stamp_of(head_doc)), date_rank(stamp_of(base_doc))
    if head_stamp is not None:
        # from a named stamp or from following, onto a date stamp of the line
        return base_stamp is None or head_stamp >= base_stamp
    return False


def date_rank(stamp):
    """A date stamp's place in the order (2026-12-05 < 2026-12-05.2), or None."""
    m = DATE_STAMP.fullmatch(stamp) if isinstance(stamp, str) else None
    return (m.group(1), int(m.group(2) or 1)) if m else None


def no_downgrade(base, found, platform, head_doc=None):
    """Adopted standards only go up: refuse a head that names a lower standard
    than its base, or none where the base names one. The same for
    `[platform]`: a toolchain the base names may not disappear. `base` is a
    Commit; `found` and `platform` are the head's. The notes for the summary
    come back.

    A base whose pointer is there but Unreadable would refuse every pull
    request, the one that repairs it too. Then the head must name at least
    the highest version the base's pointer files spell out anywhere in
    their text (a comment too), and at least ENFORCED: what the base meant
    is not known, so the head may not be lower than anything it could have
    meant that this script knows. The base's [platform] is still compared when
    its file is TOML (only its [standard] is bad); it is not compared only
    when the file cannot be parsed at all."""
    try:
        was, before = pointer(base, history=True)
    except Unreadable as e:
        floor = spelled_out(base)
        if found is None or rank(found) < rank(floor):
            raise ConfigError(f"{e}; with the base's standard unreadable, this head must name {floor} or later, "
                              f"the highest version the base's pointer spells out")
        parsed, before = base_platform(base)
        platform_kept(base, before, platform)
        compared = ("its [platform] is compared" if parsed
                    else "the base's [platform] is not compared, since its file cannot be parsed")
        return [f"The base's standard cannot be read ({e}). This head names {found}, at or above {floor}, "
                f"the highest version the base's pointer spells out, so it is no downgrade; {compared}."]
    base_doc = pointer_doc(base, history=True)[1]
    earlier = (was is not None and found is not None and major(found) == major(was)
               and date_rank(stamp_of(head_doc)) is not None and date_rank(stamp_of(base_doc)) is not None
               and date_rank(stamp_of(head_doc)) < date_rank(stamp_of(base_doc)))
    if earlier or (was is not None and (found is None or rank(found) < rank(was))
                   and not line_ok(was, found, base_doc, head_doc)):
        raise ConfigError(f"the standard goes down from {was} at {base.ref} to {found or 'none'}; "
                          f"an adopted standard only goes up")
    platform_kept(base, before, platform)
    return []


SPELLED = re.compile(r"(?<![\w.])v[1-9][0-9]*(?:\.[1-9][0-9]*)?(?!\w|\.[0-9])")


def spelled_out(base):
    """The highest version this script knows that the base's pointer files
    spell out in their text, read as bytes, and ENFORCED at least."""
    best = ENFORCED
    for name in (f"{DOT}/{STANDARD_FILE}", STANDARD_FILE, OLD_STANDARD_FILE):
        try:
            text = base.read(name)
        except Unreadable:
            text = git_bytes("show", f"{base.ref}:./{name}", cwd=base.root).decode("utf-8", "replace")
        except ConfigError:
            continue
        for v in SPELLED.findall(text or ""):
            try:
                v = checked_version(v, name)
            except ConfigError:
                continue
            if rank(v) > rank(best):
                best = v
    return best


def base_platform(base):
    """(whether the base's tehas.toml parsed as TOML, its [platform]), for a
    base whose [standard] is bad."""
    try:
        name, text = located(base, STANDARD_FILE, history=True)
        if text is None:
            return False, None
        return True, parse_toml(text, base.where(name)).get("platform")
    except ConfigError:
        return False, None


def platform_kept(base, before, platform):
    """A toolchain the base declares may not disappear at the head."""
    after = platform if isinstance(platform, dict) else {}
    if before is not None and not isinstance(before, dict):
        # The base declared its toolchains in a shape that has no keys to
        # compare; the head keeps a [platform] that names them.
        if not after:
            raise ConfigError(f"{base.where(STANDARD_FILE)}: [platform] is there (not a table) and this head has "
                              f"none; a declared toolchain only moves forward: name them in a [platform] table")
    elif before:
        gone = sorted(set(before) - set(after))
        if gone:
            raise ConfigError(f"[platform] loses {', '.join(gone)} against {base.ref}; "
                              f"a declared toolchain only moves forward")


def living(version):
    """Whether a version belongs to a living line: a major from LIVING_FROM,
    or one of LIVING_SINCE."""
    return rank(version)[0] >= LIVING_FROM or major(version) in LIVING_SINCE


def rank(version):
    """A version's place in the order: v2 < v2.1 < v2.10 < v3 < std4."""
    return tuple(int(n) for n in version.removeprefix("std").removeprefix("v").split("."))


def same_name(value):
    """The name a version is kept under: `std2` and `std3` are `v2` and
    `v3`, the same lines spelled as the majors from std4 are. Anything
    else is returned as it is."""
    m = VERSION.fullmatch(value) if isinstance(value, str) else None
    if m and m.group(1) == "std" and int(m.group(2)) in (2, 3):
        return "v" + value[3:]
    return value


def major(version):
    """`v3` for `v3` and `v3.1`, `std4` for `std4.1`."""
    return version.split(".")[0]


def standard_in_doc(doc, name, history=False):
    table = doc.get("standard")
    if table is None:
        # Fail closed: a file that exists names its standard. A near miss
        # ([Standard], [standards], a top-level version) must not read as
        # "no standard" and switch the checks off.
        raise Unreadable(f"{name}: no [standard] table; write [standard] url = \"{STANDARD_URL}\", "
                         f"version = \"{ENFORCED}\" (a repository that names no standard has no {STANDARD_FILE})")
    if not isinstance(table, dict):
        raise Unreadable(f"{name}: [standard] must be a table")
    extra = sorted(set(table) - STANDARD_KEYS)
    if extra:
        raise Unreadable(f"{name}: [standard] has keys this script does not know: {', '.join(extra)}")
    if "version" not in table:
        raise Unreadable(f"{name}: [standard] has no version; write one of {known()}")
    version = checked_version(table["version"], name)
    url = table.get("url")
    if url is None:
        raise Unreadable(f"{name}: [standard] has no url; write url = \"{STANDARD_URL}\"")
    if url != STANDARD_URL:
        raise Unreadable(f"{name}: [standard] url is {url!r}; this script checks {STANDARD_URL} only, "
                         f"and another standard brings its own script")
    stamp = table.get("stamp")
    if stamp is not None:
        # the optional key that freezes a line pointer at one stamp: a date
        # tag of the line, or one of its first named stamps (v3.0, v3.1).
        # With no stamp, `vN` follows the line: each run resolves the latest
        if "." in version:
            raise Unreadable(f"{name}: stamp freezes a line pointer; version {version} is a stamp itself")
        if not living(version):
            raise Unreadable(f"{name}: {version} is a frozen line, it has no stamps to freeze at")
        m = STAMP_TAG.fullmatch(stamp) if isinstance(stamp, str) else None
        dated = isinstance(stamp, str) and DATE_STAMP.fullmatch(stamp)
        if dated:
            try:
                datetime.date.fromisoformat(dated.group(1))
            except ValueError:
                dated = None
        if not dated and (not m or f"v{m.group(1)}" != version):
            raise Unreadable(f"{name}: stamp {stamp!r} is not a stamp of {version}; write the date tag of the "
                             f"stamp to freeze at, such as \"2026-12-05\", or leave stamp out to follow the line")
        first = LIVING_SINCE.get(version, f"{version}.0")
        if m and rank(stamp) < rank(first):
            raise Unreadable(f"{name}: stamp {stamp} is below {version}'s first stamp {first}; "
                             f"what came before it is frozen history")
    return version


def standard_in_line(text, name):
    """The first line that is not empty and not a `#` comment."""
    for line in text.splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            return checked_version(line, name)
    raise Unreadable(f"{name}: empty; write one of {known()}")


def known():
    def spelled(v):
        if v not in MINORED:
            return v
        if rank(v)[0] >= LIVING_FROM:
            return f"{v} with its stamp, {v}.0, {v}.1, ..."
        return f"{v}, {v}.1, {v}.2, ..."
    return ", ".join(spelled(v) for v in STANDARDS)


def checked_version(value, name):
    """A version this script knows: a major of STANDARDS, or a minor `vN.M`
    (M from 1, no leading zero) of a major in MINORED. A later major is
    refused by name; anything else is no standard."""
    if not isinstance(value, str):
        raise Unreadable(f"{name}: the version must be a string such as \"v2\"")
    m = VERSION.fullmatch(value)
    if m and m.group(1) == "v" and int(m.group(2)) >= STD_FROM:
        raise Unreadable(f"{name}: {value!r} is not a standard; from std{STD_FROM} a major is named stdN, "
                         f"write \"std{value[1:]}\"")
    if m and m.group(1) == "std" and int(m.group(2)) < STD_FROM:
        if int(m.group(2)) not in (2, 3):
            raise Unreadable(f"{name}: {value!r} is not a standard; write one of {known()}")
        value = same_name(value)
        m = VERSION.fullmatch(value)
    if m and int(m.group(2)) > rank(SCRIPT)[0]:
        # Not Unreadable: a base at a later standard is no repair to make,
        # it asks for that standard's script.
        raise ConfigError(f"{name}: standard {value} is newer than this script; this script is tehas-standard "
                          f"{SCRIPT}, take the script of {value} for {value}")
    if not m or (m.group(3) and major(value) not in MINORED) or \
            (m.group(3) == "0" and int(m.group(2)) < LIVING_FROM):
        raise Unreadable(f"{name}: {value!r} is not a standard; write one of {known()}")
    return value


def check_platform(table):
    """The head's `[platform]` (None when it has none), checked: the
    toolchains the repository builds or checks with, each at a major this
    standard allows."""
    if table is None:
        return
    if not isinstance(table, dict):
        raise ConfigError(f"{STANDARD_FILE}: [platform] must be a table")
    for key in sorted(table):
        allowed = PLATFORM_ALLOWED.get(key)
        if allowed is None:
            raise ConfigError(f"{STANDARD_FILE}: [platform] has a key this script does not know: {key} "
                              f"(it knows {', '.join(sorted(PLATFORM_ALLOWED))})")
        value = table[key]
        if not isinstance(value, str) or value not in allowed:
            raise ConfigError(f"{STANDARD_FILE}: [platform] {key} = {value!r}; this standard allows "
                              f"{', '.join(sorted(allowed))}")


def skipped(found, summary, notes=()):
    said = f"is {found}" if found else f"is not set (no {STANDARD_FILE})"
    out = ["## Architecture test", ""] + [n + "\n" for n in notes]
    out += [f"Skipped: this repository's standard {said}. The checks are enforced at {ENFORCED}. "
            f"Once the first refactoring runs are done, write this table in `{STANDARD_FILE}`:",
            "", "```toml", "[standard]", f"url = \"{STANDARD_URL}\"", f"version = \"{ENFORCED}\"", "```",
            "", "`--force` shows the counts now."]
    return write(out, summary, 0)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--config", help=f"the checks (default {DOT}/{CONFIG_FILE}, else {CONFIG_FILE})")
    ap.add_argument("--base", help="the pull request's base, as a git ref")
    ap.add_argument("--summary", default=os.environ.get("GITHUB_STEP_SUMMARY"), help="a file to append the summary to")
    ap.add_argument("--root", default=".")
    ap.add_argument("--force", action="store_true", help=f"run the checks below standard {ENFORCED}")
    ap.add_argument("--from", dest="source", help=f"where a follower reads the standard (default ${FROM_ENV}, "
                                                  f"else {STANDARD_URL})")
    a = ap.parse_args(argv)
    try:
        head = WorkTree(a.root)
        found, doc = pointer_doc(head)
        platform = None if doc is None else doc.get("platform")
        check_platform(platform)
        named = stamp = None
        if found is not None and isinstance((doc or {}).get("standard"), dict):
            named = doc["standard"].get("version")
            stamp = doc["standard"].get("stamp")
        line = follows(doc) if found is not None else None
        live = {}
        if stamp:
            print(f"architecture: {named} frozen at {stamp}")
        name = located(head, STANDARD_FILE)[0]
        profiles, sums = pin_of(doc, name, found, line)
        verify_pin(a.root, sums, name)
        if line is not None:
            live[line] = Line(line, a.source)
            print(f"architecture: {line} resolved to {live[line].stamp} ({live[line].commit[:12]})")
        config_names = (CONFIG_FILE, f"{DOT}/{CONFIG_FILE}")
        by_name = a.config is None or a.config in config_names
        config = config_name(head) if by_name else a.config
        if a.config is not None and by_name and a.config != config:
            raise ConfigError(f"--config {a.config}: this repository's checks are {config}")
        notes, base_config, base_defs = [], None, None
        if line is not None:
            notes += live[line].notes + script_behind(a.root, sums, live[line])
            notes += pinned_against_stamp(a.root, sums, doc.get("checks", {}).get("synced"), live[line])
        elif sums:
            notes.append(f"Note: the pinned files were not compared: frozen at {stamp or named}, and a frozen run fetches nothing.")
        elif found is not None and rank(found) >= rank(ENFORCED):
            notes.append("Note: no file is pinned, so none was compared with the standard's.")
        if a.base:
            verify_base(a.root, a.base)
            base = Commit(a.root, a.base)
            notes += no_downgrade(base, found, platform, doc)
            # a known name is found in the base the same way, so the pull
            # request that moves the file is still compared with its base
            base_config = config_name(base, history=True) if by_name else a.config
            base_defs = libraries_at_base(base, live)
        enforced = found is not None and rank(found) >= rank(ENFORCED)
        if not enforced and not a.force:
            return skipped(found, a.summary, notes)
        defs = libraries(live[line] if line is not None else head, profiles)
        # --force below v2 runs v2's checks, and only those
        return run(a.root, config, a.base, a.summary, notes, found if enforced else ENFORCED, platform,
                   defs, base_config, base_defs, profiles, name, named=named)
    except (ConfigError, OSError) as e:
        print(f"architecture: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
