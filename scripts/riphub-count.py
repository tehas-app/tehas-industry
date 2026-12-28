#!/usr/bin/env python3
# Copyright 2026 Jani Tarvainen
# SPDX-License-Identifier: Apache-2.0
"""riphub-count: lines that still name GitHub, per package and category.

  riphub-count.py [--repo DIR] [--commit REV] [--allow FILE|none] [--fields FILE] [--json]
  riphub-count.py --check MAXFILE   exit 1 when the total or a category rose
  riphub-count.py --write MAXFILE   record today's counts as the ceiling
  riphub-count.py --gate            refuse a ceiling or exception row that does not hold
  riphub-count.py --sample N [--category C] [--seed S]   random hits, to judge
  riphub-count.py --list [--category C]                  every hit

Categories (plan section 3, measure 2); a line may count in several, the
total counts it once:
  name      the word github, any case
  host      a GitHub host (github.com, api.github.com, githubusercontent,
            github.io, ghcr.io)
  api_path  an API path at the start of a string, after a verb or a host
            (/repos/, /graphql, /search/issues, /user, /users/, /orgs/,
            /installations, /app/...)
  token     a token name or shape (GH_TOKEN, GITHUB_TOKEN, GH_CONFIG_DIR,
            ghp_ ghs_ ghu_ gho_ ghr_ github_pat_)
  gh_call   gh as a word of its own (a spawn of "gh", `gh api`, gh-shim)
  gh_ident  an identifier with the word Gh, gh or GH in it (GhRunner, gh_stub,
            host_gh, GH_BOUND); "high", "ghost", GHSA and base64 do not match
  graphql   a field or event name of .tehas/riphub-graphql-fields.txt
  path      a tracked file whose path names GitHub (one per file)
  maybe     names shared with other APIs (createdAt, pageInfo): not in total

Files are the tracked ones: of the working tree (`git ls-files`), or with
--commit of that commit, read from git alone (no working tree needed). The
allowlist is .tehas/no-github.allow and the field list
.tehas/riphub-graphql-fields.txt, both of the same tree or commit, unless
--allow or --fields names another. The allowlist is one glob per line (`#`
comments; `*` crosses `/`; a glob ending in `/` is the folder). A package is
the first two path parts under crates/, console/, docs/, host/, skills/ or
vendor/, else the first part; "(root files)" are the files at the top.
--check fails on a rise of the total or of a category's total; a package
that rose while the total did not is a move, printed and passed.

--gate prints one line per refusal and exits 1, or prints nothing and exits
0. It refuses when the ceiling .tehas/riphub-count.max is absent, does not
parse, or is not what --write would write: it differs from the measurement
in a package or a category total, has a row for a package the measurement
does not have (a zero row too) or a key in "total" that is not a category
or "total". It refuses when a package measured above zero has no row in
.tehas/riphub-exceptions.tsv; when a row of that file has an empty why, a
ticket that is not owner/repo#N, a count that is not a number or is not the
measured count of its package; when a row or a package of the ceiling names
a package with no tracked file; and when the file does not start with its
header line, a row has not four tab-separated fields or a package is on two
rows. In the exceptions file, lines starting with # and empty lines are
comments; an absent file has no rows.
Exit: 0 printed or held, 1 a count rose or the gate refused, 2 git or the
commit cannot be read, 64 bad usage.
"""
import argparse, bisect, fnmatch, json, os, random, re, subprocess, sys
from collections.abc import Callable, Collection, Iterable, Iterator, Sequence
from typing import NoReturn, TypedDict

HERE = os.path.dirname(os.path.abspath(__file__))
CATS = ("name", "host", "api_path", "token", "gh_call", "gh_ident", "graphql", "path")
NESTED = ("crates", "console", "docs", "host", "skills", "vendor")
DELETED = ("console/github", "crates/github-client")
ALLOW = ".tehas/no-github.allow"
FIELDS = ".tehas/riphub-graphql-fields.txt"
CEILING = ".tehas/riphub-count.max"
EXCEPTIONS = ".tehas/riphub-exceptions.tsv"
EXCEPTIONS_HEADER = "package\tcount\tticket\twhy"
TICKET = re.compile(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+#[1-9][0-9]*")
# How many differences a refusal names before it counts them.
NAMED_MAX = 5

# A path and its bytes, None where it is no plain file.
Entry = tuple[str, bytes | None]
# The counted and the maybe words.
Fields = tuple[list[str], list[str]]
# A count for each category, maybe and total.
Row = dict[str, int]
# A path, a line's number, its categories and the line.
Hit = tuple[str, int, list[str], str]
# A name, what the ceiling says and what was measured.
Rise = tuple[str, int, int]


class Result(TypedDict):
    """What count() gives."""
    packages: dict[str, Row]
    files: dict[str, Row]
    hits: list[Hit]
    unused: list[str]


class Report(TypedDict):
    """What report() gives, and --json prints."""
    categories: list[str]
    packages: dict[str, Row]
    total: Row
    deleted: list[str]
    total_without_deleted: Row
    unused_globs: list[str]


class Ceiling(TypedDict, total=False):
    """What the ceiling's file holds."""
    packages: dict[str, int]
    total: dict[str, int]

ESC = re.compile(r"\\[ntr]")
NAME = re.compile(r"github", re.I)
HOST = re.compile(r"github(?:usercontent|assets|app)?\.(?:com|io)\b|githubusercontent|\bghcr\.io\b", re.I)
_START = r"(?:[\"'`]|\b(?:GET|POST|PUT|PATCH|DELETE|HEAD)[ \t]+|://[A-Za-z0-9_.:@${}-]+)"
_END = r"(?=[\"'`/?]|\s|$)"
_SLASHED = (r"/(?:repos/|graphql(?![A-Za-z0-9_])|search/(?:issues|code|repositories|commits)\b"
            r"|user" + _END + r"|users/|orgs/|installations?" + _END +
            r"|app/(?:installations|manifests|hook)|app(?=[\"'`])|app-manifests/|rate_limit\b)")
# with no leading slash, only as gh's argument or as a filled-in template
_ARGV = (r"\bapi[\"',\s]+(?:-[^\s\"',]+[\"',\s]+(?:[A-Z]+[\"',\s]+)?)*"
         r"(?:repos/|graphql\b|search/|rate_limit\b|user\b|users/|orgs/|installation\b|app\b)")
_BARE = r"[\"'`]repos/(?:[{$<]|[A-Za-z0-9_.-]+/[A-Za-z0-9_.{}$-]+/)"
API = re.compile(_START + _SLASHED + "|" + _ARGV + "|" + _BARE, re.M)
TOKEN = re.compile(r"\b[A-Z0-9_]*(?:GH|GITHUB)_[A-Z0-9_]*TOKEN[A-Z0-9_]*\b|\bGH_(?:CONFIG_DIR|HOST|ENTERPRISE_[A-Z_]+)\b"
                   r"|(?<![A-Za-z0-9_])gh[pousr]_|github_pat_")
CALL = re.compile(r"(?<![A-Za-z0-9_])gh(?![A-Za-z0-9_])")
IDENT = re.compile(r"[A-Za-z0-9_]*(?:gh|Gh|GH)[A-Za-z0-9_]*")
WORDS = re.compile(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+|[0-9]+")
B64 = re.compile(r"[A-Za-z0-9+/=]{40,}")


def gh_ident(token: str) -> bool:
    """True when the identifier has gh as a word of its own."""
    if token in ("gh",) or "github" in token.lower():
        return False
    if "_" not in token:
        words = WORDS.findall(token)
        if len(words) >= 4 and sorted(len(w) for w in words)[len(words) // 2] <= 2:
            return False  # a random string, not a name
        if len(token) >= 24 and any(c.isdigit() for c in token):
            return False
    for part in token.split("_"):
        for w in WORDS.findall(part):
            if w.lower() == "gh":
                return True
    return False


def lines(text: str) -> list[str]:
    """The lines of a text as a file opened as text reads them."""
    return text.replace("\r\n", "\n").replace("\r", "\n").split("\n")


def parse_fields(text: str) -> Fields:
    """(counted, maybe) word lists from the text of a field list."""
    sure: list[str] = []
    maybe: list[str] = []
    for raw in lines(text):
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        (maybe if s.startswith("?") else sure).append(s.lstrip("?"))
    return sure, maybe


def load_fields(path: str | None = None) -> Fields:
    """(counted, maybe) word lists from a file, by default the tree's field list."""
    with open(path or os.path.join(os.path.dirname(HERE), FIELDS), encoding="utf-8") as h:
        return parse_fields(h.read())


def find_words(text: str, words: Iterable[str]) -> Iterator[int]:
    """Offsets where one of the words stands whole in text."""
    wordy: Callable[[str], bool] = lambda c: c.isalnum() or c == "_"
    for w in words:
        head, tail = wordy(w[0]), wordy(w[-1])
        at = text.find(w)
        while at >= 0:
            end = at + len(w)
            if not (head and at and wordy(text[at - 1])) and not (tail and end < len(text) and wordy(text[end])):
                yield at
            at = text.find(w, at + 1)


_FIELDS: Fields | None = None


def _blank(m: re.Match[str]) -> str:
    return " " * (m.end() - m.start())


def classify_text(text: str, fields: Fields | None = None) -> dict[int, set[str]]:
    """{line number: set of categories} for the lines of text that count."""
    global _FIELDS
    if fields is None:
        if _FIELDS is None:
            _FIELDS = load_fields()
        fields = _FIELDS
    s = ESC.sub("  ", text)
    starts = [0] + [m.end() for m in re.finditer(r"\n", s)]
    out: dict[int, set[str]] = {}

    def mark(rx: re.Pattern[str], cat: str, src: str, ok: Callable[[str], bool] | None = None) -> None:
        for m in rx.finditer(src):
            if ok is None or ok(m.group(0)):
                out.setdefault(bisect.bisect_right(starts, m.start()), set()).add(cat)
    low = s.lower()
    if "github" in low:
        mark(NAME, "name", s)
    if "gh" in low or "github" in low:
        mark(HOST, "host", s)
        mark(TOKEN, "token", s)
    if "gh" in low:
        bare = B64.sub(_blank, s)
        mark(CALL, "gh_call", bare)
        mark(IDENT, "gh_ident", bare, gh_ident)
    if "/" in s or "api" in s or "app" in s:
        mark(API, "api_path", s)
    for cat, words in (("graphql", fields[0]), ("maybe", fields[1])):
        for at in find_words(s, words):
            out.setdefault(bisect.bisect_right(starts, at), set()).add(cat)
    return out


def classify(line: str, fields: Fields | None = None) -> set[str]:
    """The set of categories one line counts in ("maybe" included)."""
    return classify_text(line.replace("\n", " "), fields).get(1, set())


def package(path: str) -> str:
    parts = path.split("/")
    if len(parts) == 1:
        return "(root files)"
    if parts[0] in NESTED and len(parts) > 2:
        return parts[0] + "/" + parts[1]
    return parts[0]


def parse_allow(text: str) -> list[str]:
    globs = []
    for raw in lines(text):
        s = raw.split(" #")[0].strip()
        if s and not s.startswith("#"):
            globs.append(s)
    return globs


def read_allow(path: str) -> list[str]:
    with open(path, encoding="utf-8") as h:
        return parse_allow(h.read())


def allowed(path: str, globs: Iterable[str]) -> str | None:
    for g in globs:
        if g.endswith("/"):
            if path.startswith(g):
                return g
        elif fnmatch.fnmatchcase(path, g):
            return g
    return None


class Unreadable(Exception):
    """git, the commit or a file the count needs cannot be read."""


def git(repo: str, *args: str, data: bytes | None = None) -> bytes:
    try:
        r = subprocess.run(["git", "-C", repo, *args], input=data, capture_output=True)
    except OSError as e:
        raise Unreadable(f"git cannot run: {e}")
    if r.returncode:
        why = r.stderr.decode("utf-8", "replace").strip().split("\n")[0]
        raise Unreadable(f"git {args[0]} failed: {why or 'exit ' + str(r.returncode)}")
    return r.stdout


def tracked(repo: str) -> list[Entry]:
    """(path, bytes or None) of every tracked file of the working tree."""
    names = git(repo, "ls-files", "-z").decode("utf-8", "replace").split("\0")
    out: list[Entry] = []
    for f in filter(None, names):
        full = os.path.join(repo, f)
        try:
            if os.path.islink(full) or not os.path.isfile(full):
                out.append((f, None))
                continue
            with open(full, "rb") as h:
                out.append((f, h.read()))
        except OSError:
            out.append((f, None))
    return out


def committed(repo: str, rev: str) -> list[Entry]:
    """(path, bytes or None) of every file of a commit, read from git alone.

    A symlink or a submodule reads as None, as the working tree reads them.
    """
    try:
        commit = git(repo, "rev-parse", "--verify", "--quiet", "--end-of-options", rev + "^{commit}").decode().strip()
    except Unreadable:
        raise Unreadable(f"no commit {rev} in {repo}")
    listing: list[tuple[str, str | None]] = []
    blobs: list[str] = []
    for entry in filter(None, git(repo, "ls-tree", "-r", "-z", "--full-tree", commit).split(b"\0")):
        meta, path = entry.split(b"\t", 1)
        mode, kind, sha = meta.decode().split(" ")
        is_blob = kind == "blob" and mode != "120000"
        listing.append((path.decode("utf-8", "replace"), sha if is_blob else None))
        if is_blob:
            blobs.append(sha)
    raw = git(repo, "cat-file", "--batch", data="".join(s + "\n" for s in blobs).encode()) if blobs else b""
    content: dict[str, bytes] = {}
    at = 0
    for sha in blobs:
        nl = raw.index(b"\n", at)
        head = raw[at:nl].split(b" ")
        if len(head) != 3 or head[1] != b"blob":
            raise Unreadable(f"git cat-file gave no blob for {sha}")
        size = int(head[2])
        content[sha] = raw[nl + 1:nl + 1 + size]
        at = nl + 1 + size + 1
    return [(path, content[sha] if sha else None) for path, sha in listing]


def count(entries: Iterable[Entry], globs: Sequence[str] = (), fields: Fields | None = None,
          keep_hits: bool = False) -> Result:
    """Counts over (path, bytes) pairs.

    Returns {"packages": {pkg: row}, "files": {path: row}, "hits": [...],
    "unused": [globs that matched nothing]}; a row has every category, maybe,
    total (distinct lines plus the path hit) and, for packages, files.
    """
    zero: Callable[[], Row] = lambda: dict({c: 0 for c in CATS}, maybe=0, total=0)
    pkgs: dict[str, Row] = {}
    files: dict[str, Row] = {}
    hits: list[Hit] = []
    used: set[str] = set()
    for path, data in entries:
        g = allowed(path, globs)
        if g is not None:
            used.add(g)
            continue
        row = zero()
        if NAME.search(path):
            row["path"] = row["total"] = 1
            if keep_hits:
                hits.append((path, 0, ["path"], path))
        if data is not None and b"\0" not in data[:4096]:
            text = data.decode("utf-8", "replace")
            lines = text.split("\n")
            for n, cats in sorted(classify_text(text, fields).items()):
                line = lines[n - 1]
                for c in cats:
                    row[c] += 1
                if cats != {"maybe"}:
                    row["total"] += 1
                if keep_hits:
                    hits.append((path, n, sorted(cats), line))
        if not row["total"] and not row["maybe"]:
            continue
        files[path] = row
        p = pkgs.setdefault(package(path), dict(zero(), files=0))
        for k, v in row.items():
            p[k] += v
        p["files"] += bool(row["total"])
    return {"packages": pkgs, "files": files, "hits": hits, "unused": [g for g in globs if g not in used]}


def totals(pkgs: dict[str, Row], skip: Collection[str] = ()) -> Row:
    keys = CATS + ("maybe", "total", "files")
    return {k: sum(r[k] for p, r in pkgs.items() if p not in skip) for k in keys}


def report(result: Result, deleted: Sequence[str] = DELETED) -> Report:
    pkgs = {k: v for k, v in result["packages"].items() if v["total"]}
    return {"categories": list(CATS), "packages": pkgs, "total": totals(pkgs),
            "deleted": [d for d in deleted if d in pkgs],
            "total_without_deleted": totals(pkgs, deleted), "unused_globs": result["unused"]}


def table(rep: Report) -> str:
    head = ["Package"] + list(CATS) + ["total", "files", "maybe"]
    out = ["| " + " | ".join(head) + " |", "|---" * len(head) + "|"]
    line: Callable[[str, Row], str] = lambda name, r: "| " + " | ".join([name] + [str(r[c]) for c in head[1:]]) + " |"
    for k, r in sorted(rep["packages"].items(), key=lambda kv: (-kv[1]["total"], kv[0])):
        out.append(line(k, r))
    out.append(line(f"**total, {len(rep['packages'])} packages**", rep["total"]))
    if rep["deleted"]:
        out.append(line("**without " + ", ".join(rep["deleted"]) + "**", rep["total_without_deleted"]))
    return "\n".join(out)


def check(rep: Report, was: Ceiling) -> tuple[list[Rise], list[Rise]]:
    """(rises that fail, moves that pass) against a recorded ratchet."""
    fail: list[Rise] = []
    note: list[Rise] = []
    if rep["total"]["total"] > was.get("total", {}).get("total", 0):
        fail.append(("total", was.get("total", {}).get("total", 0), rep["total"]["total"]))
    for c in CATS:
        w = was.get("total", {}).get(c, 0)
        if rep["total"][c] > w:
            fail.append((c, w, rep["total"][c]))
    for k, r in sorted(rep["packages"].items()):
        w = was.get("packages", {}).get(k, 0)
        if r["total"] > w:
            note.append((k, w, r["total"]))
    return fail, note


def ceiling_refusals(rep: Report, text: str | None, present: set[str], where: str) -> list[str]:
    """Why the ceiling's text is not the measurement, one line each."""
    if text is None:
        return [f"{CEILING} is absent {where}"]
    try:
        was = json.loads(text)
    except ValueError as e:
        return [f"{CEILING} {where} does not parse: {e}"]
    shaped = (isinstance(was, dict) and isinstance(was.get("packages"), dict) and isinstance(was.get("total"), dict)
              and all(type(v) is int for v in list(was["packages"].values()) + list(was["total"].values())))
    if not shaped:
        return [f"{CEILING} {where} does not parse: it is not {{\"packages\": {{package: count}}, \"total\": {{category: count}}}}"]
    out: list[str] = []
    diffs: list[str] = []
    measured = {k: r["total"] for k, r in rep["packages"].items()}
    for k in sorted(set(was["packages"]) | set(measured)):
        w, m = was["packages"].get(k, 0), measured.get(k, 0)
        if w != m:
            diffs.append(f"{k} {w}, measured {m}")
    for c in CATS + ("total",):
        w, m = was["total"].get(c), rep["total"][c]
        if w != m:
            diffs.append(f"total {c} {'absent' if w is None else w}, measured {m}")
    if diffs:
        more = f"; and {len(diffs) - NAMED_MAX} more" if len(diffs) > NAMED_MAX else ""
        out.append(f"{CEILING} {where} differs from the measurement in {len(diffs)} place{'s' if len(diffs) != 1 else ''}: "
                   + "; ".join(diffs[:NAMED_MAX]) + more)
    for k in sorted(was["packages"]):
        if k not in present:
            out.append(f"{CEILING} {where} names package {k}, which has no tracked file")
        elif k not in measured:
            out.append(f"{CEILING} {where} has a row for package {k}, which the measurement does not have")
    for key in sorted(set(was["total"]) - set(CATS + ("total",))):
        out.append(f"{CEILING} {where} has the key {key} in total, which is not a category or total")
    return out


def exception_refusals(rep: Report, text: str | None, present: set[str], where: str) -> list[str]:
    """Why the exceptions file does not hold the measurement, one line each."""
    measured = {k: r["total"] for k, r in rep["packages"].items()}
    got = (text or "").split("\n")
    out: list[str] = []
    rows: dict[str, int] = {}
    start = 0
    if text is not None:
        if got[0] == EXCEPTIONS_HEADER:
            start = 1
        else:
            out.append(f"{EXCEPTIONS} {where} does not start with its header line package<TAB>count<TAB>ticket<TAB>why")
    for n, line in enumerate(got[start:], start + 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 4:
            out.append(f"{EXCEPTIONS} {where} line {n} has {len(fields)} tab-separated fields, not four")
            continue
        pkg, num, ticket, why = fields
        if pkg in rows:
            out.append(f"{EXCEPTIONS} {where} has package {pkg} on two rows, lines {rows[pkg]} and {n}")
            continue
        rows[pkg] = n
        if not why.strip():
            out.append(f"{EXCEPTIONS} {where} line {n} ({pkg}) gives no why")
        if not TICKET.fullmatch(ticket):
            out.append(f"{EXCEPTIONS} {where} line {n} ({pkg}) has the ticket {ticket!r}, not owner/repo#N")
        if not re.fullmatch(r"[0-9]+", num):
            out.append(f"{EXCEPTIONS} {where} line {n} ({pkg}) has the count {num!r}, not a number")
        elif int(num) != measured.get(pkg, 0):
            out.append(f"{EXCEPTIONS} {where} line {n} ({pkg}) says {int(num)}, measured {measured.get(pkg, 0)}")
        if pkg not in present:
            out.append(f"{EXCEPTIONS} {where} line {n} names package {pkg}, which has no tracked file")
    for k in sorted(measured):
        if k not in rows:
            out.append(f"package {k} counts {measured[k]} {where} and has no row in {EXCEPTIONS}")
    return out


def gate(rep: Report, entries: Iterable[Entry], ceiling: str | None, exceptions: str | None, where: str) -> list[str]:
    """The refusals of --gate: the ceiling first, then the exceptions."""
    present = {package(path) for path, _ in entries}
    return ceiling_refusals(rep, ceiling, present, where) + exception_refusals(rep, exceptions, present, where)


class Parser(argparse.ArgumentParser):
    def error(self, message: str) -> NoReturn:
        self.print_usage(sys.stderr)
        self.exit(64, f"{self.prog}: {message}\n")


def main(argv: Sequence[str] | None = None) -> int:
    p = Parser(prog="riphub-count", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--repo", default=".")
    p.add_argument("--commit")
    p.add_argument("--allow")
    p.add_argument("--fields")
    p.add_argument("--json", action="store_true")
    p.add_argument("--check")
    p.add_argument("--write")
    p.add_argument("--gate", action="store_true")
    p.add_argument("--sample", type=int)
    p.add_argument("--list", action="store_true")
    p.add_argument("--category", choices=CATS + ("maybe",))
    p.add_argument("--seed", type=int, default=1)
    a = p.parse_args(argv)
    if a.gate and (a.json or a.check or a.write or a.sample is not None or a.list):
        p.error("--gate takes no --json, --check, --write, --sample or --list")
    try:
        entries = committed(a.repo, a.commit) if a.commit else tracked(a.repo)
    except Unreadable as e:
        print(f"riphub-count: {e}", file=sys.stderr)
        return 2
    held = dict(entries)

    def text(path: str) -> str | None:
        """A file of the commit, or of the working tree; None when absent."""
        if a.commit:
            data = held.get(path)
        else:
            try:
                with open(os.path.join(a.repo, path), "rb") as h:
                    data = h.read()
            except OSError:
                data = None
        return None if data is None else data.decode("utf-8", "replace")

    globs: list[str] = []
    if a.allow == "none":
        pass
    elif a.allow:
        if not os.path.exists(a.allow):
            p.error(f"no allowlist at {a.allow}")
        globs = read_allow(a.allow)
    elif (listed := text(ALLOW)) is not None:
        globs = parse_allow(listed)
    else:
        print(f"riphub-count: no allowlist at {ALLOW}, counting everything", file=sys.stderr)
    if a.fields:
        if not os.path.exists(a.fields):
            p.error(f"no field list at {a.fields}")
        fields = load_fields(a.fields)
    elif (named := text(FIELDS)) is not None:
        fields = parse_fields(named)
    else:
        print(f"riphub-count: no field list at {FIELDS}", file=sys.stderr)
        return 2
    want = a.sample is not None or a.list
    result = count(entries, globs, fields, keep_hits=want)
    if want:
        hits = [h for h in result["hits"] if not a.category or a.category in h[2]]
        if a.sample is not None:
            random.Random(a.seed).shuffle(hits)
            hits = hits[:a.sample]
        for path, n, cats, line in hits:
            print(f"{path}:{n}: [{','.join(cats)}] {line.strip()[:220]}")
        return 0
    rep = report(result)
    if a.gate:
        where = f"at {a.commit}" if a.commit else "in the working tree"
        refusals = gate(rep, entries, text(CEILING), text(EXCEPTIONS), where)
        for line in refusals:
            print(line)
        return 1 if refusals else 0
    if a.write:
        rec = {"total": {k: rep["total"][k] for k in CATS + ("total",)},
               "packages": {k: r["total"] for k, r in rep["packages"].items()}}
        with open(a.write, "w", encoding="utf-8") as h:
            json.dump(rec, h, indent=1, sort_keys=True)
            h.write("\n")
    if a.json:
        json.dump(rep, sys.stdout, indent=1, sort_keys=True)
        print()
    else:
        print(table(rep))
        for g in rep["unused_globs"]:
            print(f"riphub-count: allowlist glob matches no file: {g}", file=sys.stderr)
    if a.check:
        with open(a.check, encoding="utf-8") as h:
            fail, note = check(rep, json.load(h))
        for k, w, v in note:
            print(f"riphub-count: {k} rose from {w} to {v}" + ("" if fail else " (a move: the total did not rise)"), file=sys.stderr)
        for k, w, v in fail:
            print(f"riphub-count: {k} rose from {w} to {v}", file=sys.stderr)
        return 1 if fail else 0
    return 0


if __name__ == "__main__":
    sys.exit(main())
