---
name: millwright-triage
description: Use on a schedule (daily) or when the owner asks, to review the industry's private backlog of findings - the millwright's own and the factory's improvement proposals - and plan what becomes of each - closed as fixed or moot, merged into a duplicate, built by the factory, built by hand, or handed to another component's team. Ends in one plan table for the owner, then carries out only the rows the owner approves. Needs the millwright skill's settings and scripts.
---

# Millwright: triage the backlog

The private backlog (`MW_BACKLOG`) holds the tickets machines file: the
millwright's findings (`file-issue new`, labelled `from:millwright` and
`untriaged`) and, where the adapter says so, the factory's own improvement
loop. New work and requests from people do not go there: they are filed in
the component's own repository, where the owner reads them, and the passes
shape them (`../millwright-shape/SKILL.md`). Nothing in the backlog is built
until it is triaged.

The backlog is a filter in front of the public trackers. It keeps two kinds
of item out of public view: severe findings (below), and the many small
ones that would litter a component's tracker. Small items are still worth doing: they reach a
public tracker together, not one issue each. An item gets an issue of its
own only when it is big enough for a run by itself and safe to read in
public; the small ones go into one batch issue per area, and nothing true is
left waiting for good. This skill is that triage: it reviews
each item, plans what becomes of it, and asks the owner once for the whole
plan.

Run every script from `../millwright/scripts/` with `MW_FACTORY=<factory>`,
and keep the pass's hard rules. The adapter's `triage.md` says where each
component's work goes and what its gates are.

## Security findings stay private

The backlog is private; a component's tracker may be public, and so may its
pull requests, commits and branch names. A finding that would help someone
attack a running installation never reaches public view through triage.

- **Which:** anything `severity:critical` or `severity:high` that is about
  security, and any item, whatever its label, that shows how to get at a
  secret, run code, cross a sandbox or container boundary, act as another
  account, or deny service to a host. When unsure, treat it as one.
- **Label it `security`** in phase 1, and keep it in the backlog until it is
  fixed and deployed everywhere the adapter lists.
- **Its verdict is always `owner`.** The plan names it in one line ("a
  security finding, see backlog#<n>"), with no detail in a public place:
  not in a component issue, a pull request, a commit message, a branch name,
  a planner session, or a cycle's brief.
- **The fix is the owner's to route:** a private security advisory on the
  component, or a hand build. A factory cycle builds it only if the owner
  says so, from an issue that names the change and not the weakness ("bound
  the token's scope to one repository", not "the token can write to every
  repository").
- **Already public?** If such a finding is in a public issue, comment, log or
  pull request, tell the owner at once, outside the daily plan, with where
  it is. Do not edit or close it yourself.
- **The memory is local, the report is to the owner:** record the case
  without the exploit's detail.

## When

Daily, and when the owner asks. Not in the pass: a pass keeps the line
moving, triage decides what the line gets. A review in `millwright-improve`
may call it when the backlog has grown.

## Phase 1: review

Read only, apart from labels and one comment per item on the backlog itself.

1. **List the open items**, oldest first: `gh issue list -R "$MW_BACKLOG"
   --state open`. Skip one triaged since its last change (`triaged` label,
   no newer comment or edit).
2. **For each item, check before judging.** Read the body and its evidence.
   Then:
   - Is it still true? Check the default branch and the merged pull requests
     of its component. Read the code the item names; run it when the claim
     is about behaviour.
   - Is it already filed? `file-issue search <words>` across the backlog and
     every component's tracker.
   - What do the passes know? `mw-mem recall <topic>`; a case or lesson may
     already explain or contradict it.
3. **Give it one verdict:**

   | Verdict | When | Planned update |
   | --- | --- | --- |
   | fixed | the default branch already does it | close, naming the commit or pull request |
   | moot | the trigger is gone, or the evidence does not hold | close, with the reason |
   | batch | true but small: a wording, a log line, a minor cost | goes into the open batch issue of its component and area, or starts one; the batch is planned and queued like any issue once it is a run's worth, or after a week |
   | duplicate | an older item or a component issue covers it | merge what it adds into the older one, close this |
   | factory | one change in a component the factory builds, within its gates | a shaped issue in that component (`../millwright-shape/SKILL.md`), queued if the adapter's rule allows |
   | by hand | it touches what the factory may not change (the adapter's protected paths) | an issue in that component, marked built by hand, not queued |
   | other team | another component's code, a team the millwright does not run | stays in the backlog, labelled for that team, with the exact ask |
   | split | both sides of a boundary | one planned update per side, each with its own verdict |
   | owner | a design, a security change, a setting, a new feature | an ask (`mw-mem ask add`), with the choices |
   | security | a finding of the kind above ("Security findings stay private") | `owner`, named in one line; stays in the backlog |

   One verdict per item. Two items with one fix are one row.
4. **Write the planned update** in full for every row that creates or
   changes an issue: the title and body as the issue will read
   (`millwright-shape` for the form), the component, the blockers, and
   whether it is queued. Nothing is filed yet.
5. **Mark the item:** label it `triaged` (keep `untriaged` off) and comment
   one line: the verdict and the planned update. A comment on the backlog is
   the only write phase 1 makes outside the memory.
6. **Record:** `mw-mem act <item> triage "<verdict>: <planned update>"`.

## The plan

One table for the owner, one row per item, oldest first, with full links:

| Item | Verdict | Planned update | Needs |
| --- | --- | --- | --- |
| backlog#5 + #9 | duplicate, by hand | one tehas issue: the gate keeps each run's log, built by hand | your OK |
| backlog#8 | fixed | close: done by tehas#902 | your close |

Under it, the full text of each planned issue. A security row carries no detail beyond its backlog link. Ask once: approve
all, or name the rows to change or drop. Record it with `mw-mem ask add backlog
"<the plan's rows>"`.

## Phase 2: apply

Only the rows the owner approved, as approved.

- **New issue in a component:** create it the way the adapter allows. Where
  the factory has a planner and the item is a new work item, plan it there;
  where the body is already a cycle's issue (deliverables with paths and
  acceptance criteria), file it as written. Link it from the backlog item.
- **Merge:** add the newer item's evidence to the older one as a comment,
  link both ways.
- **Queue:** only rows the plan said to queue, and only through the pass's
  rules (not reserved, no overlap with running work, blockers set).
- **Close:** a close the harness refuses is the owner's: give the commands
  in one block, each with its reason.
- Then answer the ask (`mw-mem ask answer`), and record each change with
  `mw-mem act`.

## Report

The plan table, then after phase 2 the same table with what was done and
what still waits on the owner. One line when the backlog had nothing new.

## Learning

A verdict the owner changed is a lesson about triage: record it
(`mw-mem lesson add`). Items from the improvement loop that name files that
do not exist, or repeat what the passes already learned, are a finding about
the loop: file it with `file-issue`.
