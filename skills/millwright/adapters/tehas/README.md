# The tehas adapter

For a factory that runs tehas (a single-project appliance: GitHub issues in,
pull requests out, cycles run by pi-rukas in a container). Read with
`SKILL.md`. Causes of stops seen so far: `parks.md`.

## Settings

Beside the common ones (`SKILL.md`, Setup). In the factory's
`millwright.env` in the industry's settings repository:

```
MW_ADAPTER=tehas
MW_BACKLOG=<owner>/<backlog>   # private; where findings go
MW_COMPONENTS="tehas=<owner>/tehas pi-rukas=<owner>/pi-rukas host=-"
```

In the local `~/.config/millwright/<factory>.env`, since they belong to the
machine the millwright runs on:

```
MW_SSH_HOST=tehas-tehas        # the factory host
MW_SSH_USER=boss               # the factory's user
MW_SSH_KEY=~/.ssh/<key>        # optional
```

List every part a finding can be about: the factory's repository, the agent
(pi-rukas), the industry and its settings, and `host=-` for the machines.

The scripts run only the factory's own commands as its user, plus reads of
its logs where the API has no answer yet (marked GAP in `factory.sh`).
`factory status --sweep` reads `tehas status --json` and, with `gh`, when
`needs-human-attention` last went on each open issue that carries it. Its
`queued` is what the dispatcher could start: ready issues not running or
stopped, less those its last poll held with `skip` or `wait` (an open
planning session, an open blocker). `waiting` is tehas's own demand figure,
which counts those too.

## Words

| SKILL.md says | tehas says |
| --- | --- |
| run | cycle |
| stop, park | handoff with a cap (`needs-human-attention`, often `tehas:question`) |
| approve, queue | the label `tehas:ready`, applied by an account in `TEHAS_ALLOWED_LABELERS` |
| in review | an open PR from `feature/issue-<n>-*` that closes the issue |
| owns the issue | `tehas:running` |
| block | `tehas:blocked` plus `<!-- tehas:blocked by=12,34 -->` in a comment |
| refresh | a cycle that rebases a conflicting cycle PR, in its own lane |

## Facts that drive everything

- **A cycle sees only the issue title and body.** Comments never reach it.
- **The label approves the body as it is at labelling time.** Edit the body,
  then label. The dispatcher reads label events and checks who applied the
  label; a label that is already there makes no event. To re-approve, remove
  `tehas:ready` first, then add it.
- Test for a label with `any(.labels[].name; . == "tehas:running")`, never
  `index(...)` on the list: it answered "running" for an issue that was not,
  and a chain of edits then skipped the body but kept the relabel.
- `tehas:ready` from an allowed labeller starts a fresh cycle whatever other
  labels the issue carries.
- The dispatcher takes `tehas:urgent`, then refreshes, then `tehas:next`, then
  the lowest issue number.
- **Blocking:** the `by=` marker is read only from a **comment** by an allowed
  account. In the body it is ignored and the issue waits for good. The
  blocker numbers are issues; the issue starts when they close.
- **A requeue after a park needs a changed body.** The dispatcher holds it
  ("hold #n: its last cycle parked on <cap> and the body has not changed
  since"), even when the cause is gone. Add a one-line resume note that
  names what changed (the fix that merged), then remove and add
  `tehas:ready`.
- The blocked marker's numbers may be pull requests: the dispatcher reads
  each with `issueOrPullRequest`, and a merged one counts as closed. Block
  parked issues on the fix's pull request itself, and they start the poll
  after it merges (#727, #740).
- The dispatcher takes the lowest number first, so an epic's serial chain
  waits behind every older queued issue at each step. Give the chain's head
  (`factory chain <epic>`) `tehas:next` once its blockers close (#676).
- A cycle's pull request opens as a draft and is marked ready only when its
  review ends cleanly. When the review's fix step fails (`lens-fix-*`,
  `step-failed:lens-fix`), it stays a draft, though CI and the adversarial
  gate may be green (#748, #749, #753). The refresh never takes a draft
  (`lib/refresh.sh`: "it is a draft"), so a draft that conflicts after
  other merges stays conflicting (#759). Flag it to the owner: mark it
  ready, or rebase it.
- `tehas:question` hides an issue from refine and plan, and drops the refresh
  of its PR ("drop the refresh of #n: it carries tehas:question"). A handoff
  applies it with `needs-human-attention`, so until #817 ships no handed-off
  pull request is refreshed, and no draft is either. Taking `tehas:question`
  off an issue in review is the owner's call (the auto mode refused it).
- A question asked by an account whose comments are hidden is invisible to
  the dispatcher ("its question is not among the last 100 comments").
- A planning session open on an issue blocks cycles on it ("a planning
  session is open on it; end it first").

## Planning a split or a new issue

The planner takes the issue body's Deliverables as the spec, wherever they
sit: a request appended after them, put above them, or sent as a reply does
not narrow it (#508 and #725 drafted the whole issue five times). So make the
body the issue to file and nothing else: for a split, the first half only,
with the full earlier text left to the edit history. Name what the planner
cannot find in this repository (a pi-rukas document's fields, a store
verb's answer shape). Validated: #725's body, rewritten to the Rust half
only with a one-line note that the rest is in the edit history, drew the
first draft that matched (2026-10-26). Do this from the start of every split;
do not try a request section or a reply first. Take off `needs-human-attention`,
`tehas:question` and `tehas:ready`, and apply `tehas:plan`. One planning turn
runs at a time; a turn can take up to `TEHAS_PLAN_TIMEOUT`. Each turn ends in
a comment with boxes: answer by ticking one or by a reply. The draft ends in
**File this plan**; tick it when the draft is what was asked, or reply with
what to change. Then tick **End this planning session**, change the original
issue into the second half with a `tehas:blocked by=<filed>` marker, and
apply `tehas:ready` to the filed issue: the planner never queues it. A turn
that ends with runner exit 40 (`gate-unavailable`, `draft-invalid`) is the
planner's failure: reply to run it again. Ticking a box edits the bot's
comment, which auto mode has refused: if it does, give the owner the issue's
link and which box to tick.

## The improvement loop's proposals

`tehas:improvement` issues, filed by the bot from its reading of cycle logs.
`cross-project` on one means the fix has a pi-rukas half: that goes to the
owner, and the pi-rukas half to the backlog. Their checks have named
`test/docs_test.sh`, which does not exist; a docs-only change needs no test.

## Settings as loaded

When the factory fails closed, check what its settings resolve to:

```
ssh ... '<host>' 'source ~/tehas/env.sh; echo "repo=$TEHAS_REPO labellers=$TEHAS_ALLOWED_LABELERS"'
```

Name each setting you print, as above. A loop over `TEHAS_*` or
`PI_ENSEMBLE_*` prints the model keys (`TEHAS_MODEL_KEY_<provider>`).

The settings file is `~/.config/tehas/instance/instance.env` on the host.
Never write to it. If it is wrong, write the restore command for the owner.

## Writing an issue a cycle can finish

pi-rukas `/work` pastes title and body into its explore step and the model
writes the spec. No heading is parsed, so write for that model:

- One outcome sentence.
- `## Deliverables`, numbered, each ending `[paths: \`a\`, \`b\`]`. `,`
  separates paths; `(new)` marks a new file; a directory covers its files.
  Never ` or ` between paths, never a pattern, never a conditional ("if X, do
  Y instead"): the planner makes every alternative mandatory.
- Name every file the change will touch: the doc page that describes it, a
  test's shared helper (`test/dispatch_lib.sh`), a new test file. Anything
  else is fenced out.
- `## Acceptance criteria`: one testable bullet each, naming the test file.
- `## Out of scope` by path.
- Claims the explore agent can confirm at file:line today. Run the code before
  writing a decision about it. Correct a wrong line in place; the intent check
  reads the whole body and parks on a contradiction a later note fixes.
- When the cause is known, say "do not reproduce": explore will otherwise run
  the race or the slow test and time out.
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
  outside the count.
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

Done when: <observable checks, including scripts/verify.sh passing>.
```

Before a note says "continue from the branch" or points at files in the
workspace, check the branch is on GitHub (`gh api repos/$MW_REPO/branches/<name>`).
A fresh start removes a branch that lives only in the workspace, and the
workspace's `tmp/` with it; the intent check then parks the body for naming
them (#681 twice, #687 and #688). Never claim an expected test output you
have not read in the code: a stub's artefact is not the program's behaviour.

`gh issue view N -R $MW_REPO --json body -q .body > body.md`, edit, then
`gh issue edit N -R $MW_REPO --body-file body.md`, then the label.

## Telling causes apart

`factory park-evidence <n>` shows the cap, the park comment, the gate's
`FAILED:` lines and the branch's diff. In order:

1. The default branch's CI on the cycle's base. Red: the park is true; hold
   unstarted work until it is green, then requeue with a one-line note.
2. The `FAILED:` lines. A failing test the issue does not touch is a flake or
   the environment, not the change.
3. Green CI and "baseline red": suspect the host (its environment leaking
   into tests, load). Every such case so far was. Compare with cycles that
   passed base health on the same base. When the park names no failing
   line, run the gate on the base in a scratch checkout on the host (below)
   and read its `FAILED:` lines; then run the failing file alone a few
   times. A file that fails only inside the full gate is a load-sensitive
   test: file it, and do not requeue until it is fixed.
   The same files red in several cycles on a CI-green base is the sandbox,
   not the host: a test that reads the host (the slice, cgroups) or that the
   container's guards change (pi-rukas's public-hygiene guard blocks
   `gh api graphql` even in stubs). On 2026-10-27 `dispatch_poll_test.sh` and
   `dispatch_shadow_test.sh` parked #848 and #818 that way (backlog#6, #7).
   Requeueing parks again, so leave the line idle rather than refill it, and
   say so in the report. The finished change is in the kept workspace:
   `git diff main...<branch>` in `~/tehas/work/<repo>-<n>`, apply it on main,
   run its own tests, and open the pull request by hand.
4. The branch's diff against the deliverables' paths: a file outside them is
   a fence breach; name it or forbid it.
5. The workspace's `git status`: a dirty checkout parks the next step.
6. `push-refused:commit-pr` (non-fast-forward): the cycle's first push may
   have landed before it rewrote its commit. `git ls-remote` the branch; if it
   holds the work, read it and open the pull request from it (#793).
7. `forks_refused` above 0 on the cycle's end line and runner exit 30: the
   container hit its process limit (the baseline gate and the developer at
   once). The issue is not at fault: requeue with a one-line note.

Never run the gate on the host in the factory's environment. If it must run
there, use `env -i HOME=<scratch> PATH=/usr/bin:/bin bash scripts/verify.sh`
in a scratch checkout.

## Versions

`factory eras` groups cycles by the pi-rukas image live at their start. It
keeps the image boundaries it has seen in `~/.config/millwright/<factory>.eras`
because the host prunes images. Map a new tag to its pi-rukas commit with
`docker image inspect -f '{{index .Config.Labels "tehas.rukas"}}'` on the
host. Eras differ in which issues they ran: compare caps, not just rates,
and do not call a version better on rates alone. Run `factory eras` before
removing old images: an image pruned before eras saw it leaves no boundary,
and its runs fold into the era before (v0.14.21, 2026-10-26).

## Releases

What a patch may not carry: a store schema change (`SCHEMA_VERSION` in
`console/store/src/db.rs` moves) or an "Adopter action" an adopter must take
by hand. Either goes to the next minor.

Tag from any checkout: `scripts/tag-release.sh --patch` or `--minor`
(`--dry-run` first). It runs the gate on the remote's head, needs an
"### Adopter action" heading in `CHANGELOG.md`, and may open a polyfill
pull request instead of tagging. Deploy on the host, in order:
`tehas drain --wait 3600`, `tehas update`, `tehas limit clear`,
`~/tehas/current/install.sh --check`. A drain can take hours: a cycle runs
rounds of up to 90 minutes each, and #795 ran 222 minutes in all. Wait in
chunks (`tehas drain --wait 3600`, which exits 1 while one runs), tell a
working cycle from a stuck one by the last write of its newest
`logs/work-<n>-*.jsonl`, and never stop it to save time. Check the time on
the host (`date -u`) before calling a poll late. Before the drain, check that the host's
settings checkout is not behind (`git -C ~/tehas/settings status -sb` after a
fetch): a setting fixed in the settings repository but never pulled still
loads its old value, and a release that refuses it stops every command with
78 (v0.14.2's `TEHAS_IMPROVE_REPO`, 19 commits behind). After tagging what
is on the default branch, `release shipped <tracker> <tag> <next>` moves the
done parts under "Shipped in <tag>" and renames the tracker. A drain that answers drained while a poll is
still starting cycles is #795: until it ships, read `factory decisions` after
the drain for a `start` line before updating.

A retry on a handed-off issue whose pull request is still open starts a
fresh cycle that stops at plan on `existing-pr-detected` (#745, 25 minutes
and 52M tokens for nothing). The pull request needs the refresh or a review
fix, not a retry.

## Refusals seen

Agent harnesses have refused: `gh pr merge`, editing bot comments, writes to
host files over ssh, deleting remote branches without the owner's explicit
word. Under auto mode on 2026-10-26, also: taking a label off an issue in
review, closing a pull request or an issue (even superseded ones), and
removing a host's workspaces by exact path, though each had been checked.
Prepare the command, say why it is safe, and give it to the owner to run with
`!`. Pushing to a cycle's branch was refused too, but pushing a new branch was
not: when a cycle's pull request needs a commit (a conflict fix, a test fix),
put its commits and yours on a new branch and open a pull request from it that
closes the issue (#857 for #852). The old one closes when the new one merges
its commits.
