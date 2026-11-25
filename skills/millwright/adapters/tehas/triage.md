# tehas: triage of the backlog

Read with `../../../millwright-triage/SKILL.md`.

## What lands in the backlog

Only what machines file. A request from a person, and new work the owner
asks for, is filed straight in tehas (`writing-issues.md`), not here.

- The millwright's findings: `from:millwright`, `untriaged`, a `component:`
  and a `severity:` label.
- Cycle findings: `tehas:improvement`, and `cross-project` when the text
  names another repository of the stack. Industry 1.x filed them, and 2.0
  files none (`planning.md`, "Cycle findings"). Each names the sessions it
  read and quotes their masked console. Older ones, from the factory's own loop, link
  whole logs and have named test files that do not exist
  (`test/docs_test.sh`); a docs-only change needs no test.

A stuck pull request is not a backlog item. The pass takes it as work
(`SKILL.md`, "Stuck pull requests", and `parks.md`, section 6), so do not file
a finding for one, and close a finding that only says one stopped as a
duplicate of what the pass reports.

## Where each verdict goes

| Component | factory | by hand | other team |
| --- | --- | --- | --- |
| tehas | a tehas issue a cycle can finish (`writing-issues.md`); a new work item through `tehas:plan` (`planning.md`) | AGENTS.md rule 7: `.pi/`, `AGENTS.md`, `scripts/verify.sh`, `scripts/check-generic.sh`. The issue says "Changed by a person, not a work cycle" and gets no `tehas:ready` | - |
| pi-rukas | - | - | stays in the backlog with `component:pi-rukas` and the exact change asked of its driver |
| tehas-industry, its settings | - | the millwright's own skill PRs; a settings change is a deploy, the owner's | - |
| host | - | the owner's commands, written out | - |

A proposal with both halves is a split: the tehas half and the pi-rukas half
are separate rows.

A person's `tehas:refine` whose work touches a people-only file (the "by
hand" column) still ends in an outcome, never a park left alone: file the
cycle's half as its own issue where there is one, and ask the owner by name
for the people-only change, with the file, the exact change and the issue's
link.

## New issues and epics from a verdict

- **A new work item** (no spec yet): a brief issue in tehas written as the
  issue to file (Deliverables with paths, Acceptance criteria; `planning.md`),
  then `tehas:plan`, which runs the pi-rukas planner. When the draft is
  right, answer **Update this issue** with a reply naming its number (#874): the plan becomes that
  issue's text, and no second issue is filed.
- **A body that is already a cycle's issue** (deliverables with paths and
  acceptance criteria): file it as written. The planner calls such a body a
  duplicate of itself (#870).
- **An epic:** written by hand, each part then planned or filed as above,
  and blocked in order. The planner does not reliably file an epic's
  sub-issues (pi-rukas#1033).
- **A security finding:** never through the planner. Its brief and every
  turn post to the issue, which is public. tehas is public, so its security
  fixes stay in the backlog and are the owner's to route.

## What may be queued without asking

The owner's rule for the loop's proposals (2026-10-26, option b): a single
bug or chore in tehas, and duplicates and items already fixed, are the
millwright's to act on. Everything else is listed for the owner. In the plan
these rows still appear, marked "done under rule b", so the owner sees them.

## Constraints the planned issue names

- The bash ceiling (`scripts/bash-lines.max`) has no room: new logic in Rust,
  or the issue says which lines come out.
- The gate's own files are rule 7 (above).
- A test that would need Docker, a second host or three cycles at once
  cannot run in a cycle: that measurement is a person's, after merge.

## Which trackers are public

tehas and pi-rukas are public (checked 2026-10-28), with their pull
requests, commits and branch names; so are a cycle's brief and its planner
sessions, which post to the issue. The backlog, tehas-industry and its
settings repository are private.
This list is for reading the plan. The code decides: run `file-issue
visibility <component>` before a planned update goes to a component, and
again before a private component's security fix is filed. It counts a
repository it cannot read as public. A component whose repository changed
visibility since this list was checked follows the script, not the list.

Security findings follow `millwright-triage` ("Security findings stay
private"): the factory's container and its tokens (AGENTS.md rules 4 and
10), the MCP server's keys, and the host's settings are the usual subjects.
For tehas and pi-rukas nothing changes: the finding stays in the backlog
and the fix is the owner's to route. A finding about a private component,
such as tehas-industry, may have its approved fix proposed as an issue in
that component's own tracker, built by hand or by the factory that builds
it.

## Placeholders for tehas tickets

Cycle findings quote masked console lines, and the factory's older loop
quoted `console.txt` and `stream.jsonl` and linked `ticket-<cycle>.log.gz`
from the backlog's releases. Either can hold host paths
(`/home/<user>/tehas/...`), the instance name, the product's repository and
model names. None of that goes into a tehas ticket. Keep the
cycle id (`744-261026-140929`) and the setting names (`TEHAS_*`,
`PI_ENSEMBLE_*`); replace the rest. `scripts/check-generic.sh` in tehas
refuses a list of installation names in platform files, but not in issue
text: the check here is yours.

## Closing

Auto mode has refused closing issues. Give the owner the `gh issue close`
lines, each with `--comment` naming the reason or the commit.
