# tehas: writing and resuming issues

What a cycle reads from an issue, and how to write one it can finish. Read by `millwright-shape`.

## Writing an issue a cycle can finish

A factory of tehas 2.4 works from one block of the body and reads nothing of
the prose around it. Without the block no cycle starts: the factory takes
`tehas:ready` off again. `tehas api --json` names the feature `lean` where that
is so. Put exactly one into the body, its JSON valid:

````markdown
```pi-spec v1
{
  "problem": "tehas work takes a --driver word it does not know",
  "criteria": [
    { "id": "AC1", "text": "--driver with an unknown word exits 64", "verify": "test" }
  ],
  "scope": { "paths": ["console/cycle/src/main.rs"], "out": ["docs/"] },
  "size": "S"
}
```
````

- `problem` is what the run is for. `criteria` has at least one, `AC1`, `AC2`
  and so on; `verify` is `test`, `command` (then with a `command`) or `manual`.
  A `manual` one keeps the pull request a draft.
- `scope.paths` names every file the change may touch. Industry holds two issues
  apart by it.
- `size` is `S` or `M`. `L` is refused: split the issue.
- Ask for no test in a folder `test/`, `tests/`, `__tests__/`, `spec/` or
  `specs/`, nor in a file whose name says test or spec, and name none in
  `paths`: the driver takes such a change back. Say what can be seen to happen,
  or ask for a test beside the source.
- The block is part of the approved text. One written later ends the approval, so
  the owner applies `tehas:ready` again. It does not bring back a refresh.

The rest is for the people who read the issue, and for a factory before 2.4,
whose driver read the whole body:

- One outcome sentence.
- `## Deliverables`, numbered, each ending `[paths: \`a\`, \`b\`]`. `,`
  separates paths; `(new)` marks a new file; a directory covers its files.
  Never ` or ` between paths, never a pattern, never a conditional ("if X, do
  Y instead"): the planner makes every alternative mandatory.
- Name every file the change will touch: the doc page that describes it, a
  test's shared helper (`test/dispatch_lib.sh`), a new test file. Anything
  else is fenced out.
- `## Acceptance criteria`: one testable bullet each. For a factory before 2.4,
  name the test file.
- `## Out of scope` by path.
- Claims the explore agent can confirm at file:line today. Run the code before
  writing a decision about it. Correct a wrong line in place; the intent check
  reads the whole body and parks on a contradiction a later note fixes.
- When the cause is known, say "do not reproduce": explore will otherwise run
  the race or the slow test and time out.
  Say it for develop too, and for a flake beside the change: on 2026-10-30 a
  developer ran 64 busy loops and a test file ten times at 16 jobs to
  reproduce an unrelated flake, and loaded the whole host (#1056). Name the
  test files to run after the change, and end every ticket with: "In
  explore run no tests. In develop run only the named test files, once
  each, and commit as soon as they pass." Without it developers chased
  failures outside the change to their time bound four times on 2026-10-29
  and 30.
- Before a ticket says code is dead and can go, delete it in a scratch tree
  and run the tests that name it. Fixtures often still feed the old shape: a
  removal ticket parked on intent when 21 of 54 cases relied on the branch it
  removed, and the saved lines were 10, not 15 (#1065). Name the fixtures to
  change, and set the ceiling target from the measured cut.
- A dry-run or a read-only claim is checked against every outside call on
  that path, and a test may pin the very bug: `--dry-run` once ran a real prune
  and a case asserted it.
- A new MCP tool is proved through the request path: listed by `tools/list`
  and answered by `call`. Unit tests of its module skip the guard, so a tool
  once passed gate, takeover and CI unserved. A reader of `instance.env` is
  tested on a file that starts with a comment.
- No square brackets in a deliverable's text before its `[paths: ...]`
  list: a Rust slice type (`&[&str]`) or a jq filter there made the
  planner read the paths as `(...)` and drop the deliverable, twice (#725).
  Write a signature in words.
- Under about 4000 characters.
- Not `.github/`, `.pi/`, `CODEOWNERS`, `agents.json`, `AGENTS.md`,
  `scripts/verify.sh`, `scripts/check-generic.sh`: protected or people-only.
- In shell test stubs written with single quotes, no apostrophes in comments:
  it ends the quote.

- New logic goes into Rust (`console/`), bash only glues. The gate holds
  `bin/`, `lib/*.sh` and `libexec/` under `scripts/bash-lines.max`, and on
  2026-10-26 it had under 10 lines of room: three runs parked on it in a day
  (#745, #744, #690). Say in the issue that the bash grows by at most the room
  left, counted with `scripts/check-bash-lines.sh` on the finished tree, and
  never ask to raise the ceiling. `bootstrap.sh`, `install.sh` and `host/` are
  outside the count. On 2026-10-28 it had no room at all: #508 and #932
  finished their work and parked on it. Since v0.15.2 the check prints the
  room left on every run (#931), and the next run of #932 fitted, trimming
  other bash. When the change needs new bash, say which file's lines come
  out, or put the logic in Rust; a change in `host/` costs no room.
- An issue that moves bash into Rust must lower the count, and the gate does
  not check that: only that the count is at or under the ceiling. A target
  written as a number ("at least 80 fewer lines") was missed twice on
  2026-10-29: the cycles moved the logic and rewrote the bash to the same
  length. Name what goes instead: the functions to delete and what each file
  keeps (for example "`lib/limit.sh` keeps only `tehas_limit_read`, which calls
  the console"), and say that `scripts/bash-lines.max` is lowered in the same
  change. Check the count on the pull request before you mark it ready.
  Naming the code was not enough either: a third run (#956) kept 183 of the
  110 lines asked. Make the gate hold the target: the issue's first
  deliverable sets `scripts/bash-lines.max` to the target number (the count
  now minus the lines to cut), so `check-bash-lines.sh` fails until the cut is
  real. Run the check on main first, so the target is not already met or
  below what main holds.
- A change to what `libexec/dispatch` writes or reads (a label, a marker, a
  setting) changes the Rust dispatcher too: name `console/dispatch/src/` and
  its fixtures in `console/dispatch/tests/fixtures/`, or the run is fenced
  out of them (#690) or a merge breaks them (#759).

Size: one behaviour change, about one or two code files, one test file, one
manual page. The review loop's wall clock grows with the diff. Split anything
larger into issues chained with blocks. A Rust function, its verb and the
shell glue that calls it, with tests on both sides, is two issues: the Rust
half first, the glue blocked on it. As one, it ran out the developer's
90-minute bound again and again (#508, #725, #744).

### Resume notes

For the first round or two, append; after that replace the body with one
short spec (the edit history keeps the old text):

```
---

## Resume notes (YYYY-MM-DD)

Decision: <the answer, or the changed scope>.

Files: <paths to touch; tests to add or change>.

Scope: one pull request. Out of scope: <what to leave for #M>.

Done when: <observable checks; the named test files pass>. The factory's
gate runs on its own after develop.

In explore run no tests. In develop run only the named test files, once
each, and commit as soon as they pass.
```

Before a note says "continue from the branch" or points at files in the
workspace, check the branch is pushed (`industry-millwright branch <name>`).
A fresh start removes a branch that lives only in the workspace, and the
workspace's `tmp/` with it; the intent check then parks the body for naming
them (#681 twice, #687 and #688). Never claim an expected test output you
have not read in the code: a stub's artefact is not the program's behaviour.

`industry-millwright issue N --body > body.md`, edit, then
`industry-millwright edit N --body-file body.md`, then the label.
A body edit ends the approval: do not apply the label, hand the issue to the
owner in the chat with its link
(README, "Who starts a cycle").
