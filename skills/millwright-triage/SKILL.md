---
name: millwright-triage
description: Use on a schedule (daily) or when the owner asks, to review the industry's private backlog of findings - the millwright's own and industry's cycle findings - and plan what becomes of each - closed as fixed or moot, merged into a duplicate, built by the factory, built by hand, or handed to another component's team. Ends in one plan table for the owner, then carries out only the rows the owner approves. Needs the millwright skill's settings and scripts.
---

# Millwright: triage the backlog

The private backlog (`MW_BACKLOG`) holds the tickets machines file: the
millwright's findings (`file-issue new`, labelled `from:millwright` and
`untriaged`) and, where the adapter says so, industry's cycle findings
(`tehas:improvement`, filed by the engineer). New work and requests from people do not go there: they are filed in
the component's own repository, where the owner reads them, and the passes
shape them (`../millwright-shape/SKILL.md`). Nothing in the backlog is built
until it is triaged.

The backlog is where machine-filed tickets are triaged in private, for two
reasons. A critical finding must never reach a public tracker by accident
(below). And machine-filed tickets repeat each other: the same fault seen in
several runs files several tickets. Triage merges them there, and what
reaches the component's tracker is one processed ticket per piece of work.
Every true item is work to do, planned and queued like any other, at the
same priority: being in the backlog never makes an item secondary. This skill is that triage: it reviews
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
- **Where the fix goes depends on the component's repository.** Read it
  with `file-issue visibility <component>` in phase 1, once per component
  per triage. It prints `private` only when GitHub says so plainly; an
  error, a component with no repository, or an answer that does not read
  prints `public`. The answer decides, not a list in an adapter.
  - **Public:** the fix is the owner's to route, a private security
    advisory on the component or a hand build. A factory cycle builds it
    only if the owner says so, from an issue that names the change and not
    the weakness ("bound the token's scope to one repository", not "the
    token can write to every repository").
  - **Private:** the plan may propose the fix as an ordinary issue in the
    component's tracker, for a factory cycle to build. The verdict is still
    the owner's: nothing is filed until he approves the row. The issue
    names the change ("move `foo` to 1.4.2") and links the backlog item;
    the item stays open in the backlog until the fix is deployed.
- **Already public?** If such a finding is in a public issue, comment, log or
  pull request, tell the owner at once, outside the daily plan, with where
  it is. Do not edit or close it yourself.
- **The memory is local, the report is to the owner:** record the case
  without the exploit's detail.

## The analysis stays private, the ticket carries the conclusion

One backlog may serve several factories, and some of them build private
products: their logs carry that product's code, file names, issue text and
names. None of it may reach a public tracker, whichever component the
ticket is for. So:

The backlog item is where the detail lives: read the whole logs it links,
quote the lines that matter, compare runs, reproduce. Write that analysis on
the backlog item, as a comment. Before it becomes a ticket, check its cause
against the default branch: read the line it blames, and see that the data
fits it (which record, which page, which time). A finding's own analysis
can be wrong; a ticket built on it costs a full run and fixes nothing. The processed ticket in a public tracker
carries only what a run or a person needs to do the work:

- the problem in a sentence or two, the change, the files, how to tell it
  is done;
- at most a few short lines of evidence, and only when the work needs them;
  never a bulk log, a stream file or a console dump, and never a link to the
  backlog's log archives;
- a pseudonym for every product, organisation and project that is not the
  ticket's own component: `scripts/pseudonym "<real name>"` gives each a
  stable made-up name in the style of Ubuntu's petname ("project for
  honky-donky"), the same every time, so tickets about one project stay
  linkable. Its salt and its table stay on this machine; never write the
  table anywhere else;
- placeholders for the rest that names an installation: the product's
  repository (`<owner>/<repo>`), hosts and their addresses
  (`<host>`), instance and user names (`<instance>`, `<user>`), home and
  workspace paths (`~/tehas/work/<repo>-<n>` becomes `<workspace>`), key
  ids, session ids, model endpoints. Cycle numbers and the component's own
  issue and pull request numbers may stay;
- nothing of a product the ticket's component does not own: its code, file
  paths, test names, issue titles or text, error messages that quote it.
  Describe the platform's behaviour ("a product's test that stubs `gh`"),
  not the product's;
- a line saying where the detail is: "Analysis: backlog#<n> (private)".

Read the ticket once more before it is filed, as a stranger would: if a
line would tell them something about an installation, a key or a weakness,
take it out.

## When

Daily, and when the owner asks. Not in the pass: a pass keeps the line
moving, triage decides what the line gets. A review in `millwright-improve`
may call it when the backlog has grown.

## Failing scores, beside the stopped runs

Merged cycles are scored against written rubrics by the industry's
engineer (`docs/specs/2026-11-09-cycle-scoring.md`). Its failing scores are
programme input, read beside the backlog's findings from stopped runs:

```sh
industry-mcp failing-scores [--repo <factory>]
```

One JSON group a line: a rubric and its label, how many cycles failed it,
the run time and tokens they cost, and the costliest cycles with their
reasons. Groups come costliest first and only once three cycles failed the
same way, and a disputed or unscored score is never in one. Exit 78 means
the industry scores nothing: say so in the report, and go on.

- **A score alone files nothing and merges nothing.** A group is a lead,
  not a finding. Read the cycles it names, as a finding's evidence is read
  in phase 1 step 2: is the cause one a person could fix (a skill, an
  instruction, a setting), is it already in the backlog or the memory, is
  it still true on the default branch? Only a cause that holds becomes a
  row of the plan, with the evidence you checked, and the owner decides it
  as he decides every row.
- **Rank by cost.** Of two groups, the one that cost more run time and
  tokens is read first, not the one with more cycles.
- **The reasons stay internal.** They quote cycle records. They may go in a
  backlog comment and the memory, never in a component's tracker, a pull
  request, a commit or the chat's public places. A ticket made from a group
  is written clean, as "The analysis stays private" says.

## Phase 1: review

Read only, apart from labels and one comment per item on the backlog itself.

1. **List the open items**, oldest first: `gh issue list -R "$MW_BACKLOG"
   --state open`. Skip one triaged since its last change (`triaged` label,
   no newer comment or edit). Then read `industry-mcp failing-scores` as
   the section above says, and match each group to an open item before
   proposing a new one.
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
   | batch | true, and one of several items that one change fixes (same files, same area) | one processed ticket for the lot, naming each item, planned and queued now like any issue |
   | duplicate | an older item or a component issue covers it | merge what it adds into the older one, close this |
   | factory | one change in a component the factory builds, within its gates | a shaped issue in that component (`../millwright-shape/SKILL.md`), queued if the adapter's rule allows |
   | by hand | it touches what the factory may not change (the adapter's protected paths) | an issue in that component, marked built by hand, not queued |
   | other team | another component's code, a team the millwright does not run | stays in the backlog, labelled for that team, with the exact ask |
   | split | both sides of a boundary | one planned update per side, each with its own verdict |
   | owner | a design, a security change, a setting, a new feature | an ask (`mw-mem ask add`), with the choices |
   | security | a finding of the kind above ("Security findings stay private") | `owner`, named in one line; stays in the backlog. For a private component, it may also propose the fix as an issue in that component's tracker |

   One verdict per item. Two items with one fix are one row.
4. **Write the analysis** on the backlog item (the section above), then
   **the planned update** in full for every row that creates or
   changes an issue: the title and body as the issue will read
   (`millwright-shape` for the form), the component, the blockers, and
   whether it is queued. Nothing is filed yet. Before it goes in the plan,
   read the body against the adapter's constraints and `mw-mem recall` for
   its files: a processed ticket that leaves out a known gate stops the run
   on it with the work done, as a pass-written issue would.
5. **Mark the item:** label it `triaged` (keep `untriaged` off) and comment
   one line, the verdict and the planned update, with `file-issue comment
   <item> <body-file>`. A comment on the backlog is the only write phase 1
   makes outside the memory.
6. **Record:** `mw-mem triage add <item> <verdict> <source> <filed-at>
   "<planned update>" [security]`, where the source is `millwright` (the
   millwright's own findings), `loop` (the factory's proposals) or `other`,
   and the filing time is the item's `createdAt`. Keep the id it prints for
   phase 2. Items one row covers (a duplicate, a batch) get a row each, with
   the same planned update.

## The plan

One table for the owner, one row per item, oldest first, with full links:

| Item | Verdict | Planned update | Needs |
| --- | --- | --- | --- |
| backlog#5 + #9 | duplicate, by hand | one tehas issue: the gate keeps each run's log, built by hand | your OK |
| backlog#8 | fixed | close: done by tehas#902 | your close |

Under it, the full text of each planned issue. A security row carries no detail beyond its backlog link,
and the planned issue of a private component's fix names only the change. Ask once: approve
all, or name the rows to change or drop. Record it with `mw-mem ask add backlog
"<the plan's rows>"`.

## Phase 2: apply

Only the rows the owner approved, as approved.

- **A private component's security fix:** run `file-issue visibility
  <component>` again just before filing, and file only on `private`. On
  `public`, drop the issue and tell the owner the fix is his to route.
  Otherwise file it like any new issue below, naming the change only.
- **New issue in a component:** create it the way the adapter allows. Where
  the factory has a planner and the item is a new work item, plan it there;
  where the body is already a cycle's issue (deliverables with paths and
  acceptance criteria), file it as written. Link it from the backlog item.
- **Merge:** add the newer item's evidence to the older one as a comment
  (`file-issue comment <older item> <body-file>`), link both ways.
- **Queue:** only rows the plan said to queue, and only through the pass's
  rules (not reserved, no overlap with running work, blockers set).
- **Close:** a close the harness refuses is the owner's: give the commands
  in one block, each with its reason.
- Then answer the ask (`mw-mem ask answer`), and record each row as done:
  `mw-mem triage apply <id> [<repo>#<n>]`, naming the public ticket it
  became, if any. A close the owner runs is applied when it is closed.
- When a ticket's pull request merges, or the item is dropped or merged into
  another, close its row: `mw-mem triage outcome <id> <shipped|dropped|merged>
  [note]`. The passes do this when they see a triaged ticket ship;
  `mw-mem triage open` lists the rows still open.

## Report

The plan table, then after phase 2 the same table with what was done and
what still waits on the owner. One line when the backlog had nothing new.
End each daily report with `mw-mem triage stats`: verdicts, sources, how
many became tickets and shipped, security items, and the hours from filing
to triage and from triage to applied. Security rows are counted, never
described.

## Learning

A verdict the owner changed is a lesson about triage: record it
(`mw-mem lesson add`). Cycle findings that name files that
do not exist, or repeat what the passes already learned, are a finding about
the engineer's cycle findings: file it with `file-issue`.
