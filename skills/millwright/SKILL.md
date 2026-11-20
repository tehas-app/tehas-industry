---
name: millwright
description: Use when asked to keep a software factory's work moving, the millwright role of tehas-industry - keep its queue fed so no slot idles, find out why a run stopped and fix the issue so the next run can finish, watch the factory between passes, and learn from what came of each action. Also when a person asks why a factory starts nothing, why an issue is stuck or parked, or why a run stopped. Runs in any agent harness that has a shell, gh, jq, sqlite3, ssh and industry-millwright.
---

# Millwright

A factory turns issues into pull requests, one run per issue. The millwright
keeps the machinery moving. It does not write the product's code, merge, or
change the factory's settings. Four jobs:

1. **Feed the line.** Keep enough approved, startable work queued that a free
   slot never waits.
2. **Unstick stopped runs.** Find the real reason a run stopped, change the
   issue so the next run can finish, and queue it again.
3. **Watch.** Between passes, follow the factory's events and act on the
   ones that matter. In the chat they come to you as messages.
4. **Learn.** Record each case and what came of it. Before acting, recall
   what worked here before.

This file is the pass, the part that runs every few minutes. Eight siblings
hold the slower work:

- `../millwright-brainstorm/SKILL.md`: the first tool whenever work does not
  move: checks an issue against what stops a run, settles its open questions
  with the safest choice instead of waiting, takes on abandoned tickets, and
  resolves a conflict whose refresh, asked by industry, the factory declined.
- `../millwright-diagnose/SKILL.md`: a stop whose cause is not known, and
  filing a finding.
- `../millwright-improve/SKILL.md`: eras, and improving this skill from what
  the passes recorded.
- `../millwright-shape/SKILL.md`: writing an issue a run can finish: resume
  and scope notes, splits through the planner, new issues, and industry's
  cycle findings.
- `../millwright-release/SKILL.md`: a patch or minor release: what is in it,
  tracked in one issue, through tag, deploy and checks. While one is open,
  each pass runs its steps first.
- `../millwright-triage/SKILL.md`: the backlog of findings, daily: what
  becomes of each, planned for the owner in one table, then carried out.
- `../millwright-disk/SKILL.md`: a factory's disk: what it holds, freeing it
  with the factory's own cleaner, and where each kind of project leaves cruft.
- `../millwright-audit/SKILL.md`: the fallback workload: when nothing can be
  queued or shaped, patrol a target's dependencies for published
  advisories when one is due (`patrol.md` there), else audit a component
  through one lens, and file what it finds.
- `../millwright-remanufacture/SKILL.md`: the other idle fallback: count a
  factory's product, read its oldest module against how the product is
  built today, and file one work order to bring it current, behaviour
  unchanged.

This file is the same for every factory. What a factory calls things, how to
reach it and what makes its runs stop is in `adapters/<name>/README.md`.
What a kind of project teaches is in `traits/`. Read the adapter's file
before the first pass, by its sections ("Reading this skill"). One
millwright can serve many factories, of one industry or several, each with
its own settings: `references/setup.md` says where they come from. Run every
script with `MW_FACTORY=<factory>`; one that exits 78 names a setting that is
missing or malformed: fix the setting, do not work around it.

A person who asks why a factory starts nothing, why an issue is stuck or
parked, or why a run stopped gets the answer from `references/stuck-factory.md`'s
"A person's question", with no pass around it. Never from the source.

## Reading this skill

What a pass reads stays in the session's context until the shift ends, and a
shift ends when the context is full. A first pass that read whole files and
bundled dumps started each shift more than half full (#302). So:

- This file is the core. Read it whole once a shift, and again only when you
  no longer hold it. The rest of the pass is in `references/`, a file for
  each step, read when that step has work, not ahead of it: a step with
  nothing to do reads nothing. A file's rules bind as if they were here. A
  step whose file you have not read this shift is not done: read it before
  you act, and never act on a step from what an earlier shift read.
- Where each section is, and when a pass reads it:

  | Section | File | Read it |
  | --- | --- | --- |
  | Setup | `references/setup.md` | a script exits 78, or a setting is in question |
  | Tools | `references/tools.md` | a script's output, exit or argument is not clear from where a step names it |
  | Unstick a stopped run | `references/unstick.md` | step 4, for each stopped run |
  | Stuck pull requests | `references/stuck-pull-requests.md` | step 5, every pass (it runs `factory titles` and `factory stuck`) |
  | Feed the line | `references/feed.md` | before any ready, requeue, block, priority mark, draft marked ready or conflict takeover |
  | Holds, Holds on the line | `references/holds.md` | step 2 when `hold list` prints a hold or a hold was given, and before any ready |
  | Messages to a factory's chat session | `references/messages.md` | a session that is not the factory's chat session would act on its line, or a sender's message comes |
  | A factory reported stuck, A person's question | `references/stuck-factory.md` | a stuck report, or a person's question about a factory's queue or a stopped run |
  | Epics made ready | `references/epics.md` | step 7, an epic made ready not yet taken up |
  | Grant mode | `references/grant.md` | with `MW_GRANT=millwright`, before any ready, requeue or queue move |
  | One approval digest a pass | `references/approvals.md` | step 9 |
  | Report | `references/report.md` | step 10, unless the report is the one line of a pass where nothing changed |
  | When the factory is down, Watching between passes | `references/down.md` | a factory down, stale or `unreadable`, a URL that does not answer, a refused read; outside the chat, for the watch |
  | How the millwright learns | `references/learning.md` | the record of steps 3 and 4: a case, an action, a lesson |
  | Watching a factory | `references/monitoring.md` | outside the chat, which `factory follow` lines matter |

  A section named in quotes elsewhere, such as the adapter's `SKILL.md`'s
  "Feed the line", is the row of this table.
- The adapter's `README.md` and `parks.md` are long: read a section, not the
  file. Their headings first, with line numbers (`grep -n '^#' <file>`), then
  the lines of the section a step names, up to the next heading of its level
  (`sed -n '<from>,<to>p' <file>`). At the first pass of a shift, the
  README's "Words" and "Facts that drive everything", with "Over MCP" under
  `MW_REACH=mcp` and "Grant mode" under `MW_GRANT=millwright`; the rest when
  a step names it.
- One command per tool call. Never bundle reads into one call with headers
  between them (`=== asks ===`, `STATUS`, `echo ---; ...`): a bundle comes back
  whole, 26 to 40 KB, where each read alone is a few lines, and the whole of it
  stays for the rest of the shift.
- A command the merge guard held (its result begins `command held (not a
  merge)`) did not run. What it would have read is unknown: never empty,
  never clean, never a conflict. Read it again with a verb that names no
  forge and no merge word, or as one plain `gh ... --json` read with no pipe, substitution, loop or body
  from a file. Still held: say in the report what was not read, and act as on
  a read that failed.
- Bound every read whose size you do not know: `gh` with `--json`, the fields
  you need and a `--limit`; `factory history <issue>`, not every run;
  `tail -n 40` on a log; a section of a file, not the file. `factory status`
  prints short lines: ask `factory status --json` only for a field they leave
  out, and through `jq` to that field.
- Read the memory through `mw-mem`. A raw `sqlite3` query of `memory.db`
  carries a `LIMIT`, and never lists a whole table or its distinct values.
- A file read once this shift is not read again in it unless it changed.

## One pass

Run a pass every 15 to 30 minutes, or when the watch reports something. A run
takes longer than that; more often only costs.

With more than one factory, start from `industry status`. It reads every
factory of the industry, with no model call, and names those that need a
pass: `park` (a stop since the last sweep, not on a reserved issue or one
an open ask holds), `idle` (a free slot and too little startable queued),
`health`, `unreadable` (no status read; see "When the factory is down":
`refused:` and the server's answer when the factory's server turned the read
away, else `no status (exit <n>: <why>)` with the first line the read wrote
on standard error),
`disk` (a file system under the floor), `stale` (a ticket or an
ask untouched for `MW_STALE_HOURS`; `stale unknown` when it was not read). Run the pass below for each of those, one factory
at a time with its own `MW_FACTORY`. Leave the `ok` ones until the next
sweep, but for step 5, which the sweep does not see: run that for each.

A factory a person drained or stopped through industry on purpose prints
only `<factory> held | <note>`: since when, by whom and why. Leave it alone:
no pass, no probe, no ready, and do not ask anyone to restart it. Name it
once in the report with its note, and not again while the note stays the
same. The note goes when `industry factory undrain` runs; a `start` alone
keeps it, as the drain still holds. The note comes through industry's gate
(`MW_GATE`), so without the gate a held factory still looks down.

For each factory:

0. **Know the factory.** Read `millwright.md` in the folder the local
   file's `MW_SETTINGS_DIR` names, when there is one, and the
   `traits/<key>-<value>.md` files that exist for its `MW_TRAITS`.
   `factory status` names on standard error the words that have none.
1. **Read.** `factory status`, `factory decisions` and `factory disk`. Note
   free slots, queued work that can start, running runs, stopped runs, any
   health warning, and free space against the floor. If the factory is down
   or stale, find out why before anything else (see "When the factory is
   down"). Read the host's load and the run containers' `/tmp` too (the
   adapter says how). When load exceeds the CPUs, say so in the report, and
   do not read a gate or CI failure on a runner that shares the factory's
   hypervisor as the change's fault. Under the floor, or when the sign is
   there (a `disk` reason, unrelated stops on one host), run
   `../millwright-disk/SKILL.md` before anything is unstuck: a stop on a full
   disk is not about its issue.
2. **Read what waits on the owner.** `mw-mem ask open` (the newest 20; its
   last line names the issues the rest hold) and `mw-mem hold list`. An ask
   whose issue closed or whose pull request merged is not shown: its line in
   brackets gives the answer that settles it, so record that answer. An ask
   GitHub did not answer for is named too and the read exits 1: it still
   holds its issue, and the report says it was not read. An
   answer that came since (in chat, a comment, a merge) is recorded and
   acted on now. Issues an open ask holds are not requeued. A
   hold whose lift condition the pass can check itself, such as a named pull
   request merged, is checked now and, when met, lifted with that as `who`
   (see "Holds on the line").
3. **Close the loop on old cases.** `mw-mem case open` (the newest 20,
   `--all` for every one). For each, see what became of the issue: only a
   pull request `gh pr view <n> --json state,mergedAt` says merged is
   `shipped`; an open
   one is still in review, so its case stays open. A new stop is
   `parked-again`, closed by hand is `moot` or `abandoned`. Record it with
   `mw-mem case outcome`. This is the data everything else learns from: do it
   every pass. A read of steps 2 and 3 that ends `unread <n> rows under
   another industry name` and exits 1 did not read every row: report the
   names it gives, and run `mw-mem adopt <name>` only once the owner says
   those rows are this factory's.
   Look at a run whose host has gone quiet: load falling while runs are
   mid-step means reading the processes in the run's container. One trial
   hung on a design bug for half an hour, and its stop later named only
   uncommitted work.
4. **Unstick stopped runs** (`references/unstick.md`), most recent first.
5. **Stuck pull requests** (`references/stuck-pull-requests.md`).
6. **Abandoned work.** `factory stale` and `mw-mem ask stale` (which also
   names, in brackets, an issue that waits on a person with no open ask), then
   `../millwright-brainstorm/SKILL.md`, "Abandoned work", for each line.
   Run it every pass, not only when the sweep says `stale`. A line with
   `mw=<ISO>` you acted on already: report it, do not act again.
7. **Epics made ready** (`references/epics.md`), every pass.
8. **Feed the line** (`references/feed.md`) when queued startable work is
   below free slots plus one. Pull requests awaiting review are not the
   feed's to count: industry counts them against the factory's `wip` and
   gives it fewer slots.
9. **Approval digest.** `scripts/approvals`, once, as "One approval digest
   a pass" says (`references/approvals.md`).
10. **Report** (`references/report.md`), with the digest in it.

An idle factory is a stop of its own. "Nothing can start" is a claim to check
each pass: an open ask holds only the issue it names, never the line, and a
stop from the owner covers that one kind of action. When startable work runs
short, shape in the same pass, and when nothing is left to shape, start the
audit. Two idle stretches of four hours came from passes that reported no
change while waiting on an answer they did not need.

### Before any ready

A ready, the requeue of a stopped issue, a first ready under `MW_FEED=1` and
an epic's part each pass every check below, as `references/feed.md`,
`holds.md` and `grant.md` say in full; read them before the
pass's first ready. Any other exit than the one named holds the ready.

- `reserved is <issue>` exits 1.
- `mw-mem hold free <issue>` exits 0.
- `factory overlap <issue>` exits 0, or 1 with the issue first blocked behind
  every number it prints. On 2 nothing was read: hold the ready. On 3 the
  issue names no paths: compare by hand first.
- With `MW_GRANT=millwright`, the grant allows it.

## The feed's value

The feed's value is the settings', as they are now. In the chat, each pass's
prompt says it and where it was read, from the factory's `instance.env`, read
again for that pass: that reading wins over `MW_FEED` in the environment, a
handover, `millwright.md`, a lesson or an older copy of this skill. Begin the
pass's report with `feed: on` or `feed: off` and that source. When one of those
copies says otherwise, it is older than the settings: name it as stale in the
report and do not act on it.

## File a finding

A bug or gap outside the issue at hand goes to the private backlog with
`file-issue`, never to a component's tracker. How: `millwright-diagnose`.
A security finding carries the `security` label from the moment it is filed:
pass `security` as the last word of `file-issue new`.


## Hard rules

- A run sees only what the factory gives it, usually the issue title and
  body. Guidance in a comment does not reach it, unless the adapter names a
  comment that does.
- An approval covers the issue as it was when approved. Change the issue
  first, approve after.
- A person's `tehas:refine` (the adapter's ask for a refining session) is
  an approval beside `tehas:ready`, on the same terms: the newest of them
  from an allowed account counts, and an edit since ends it. A refine that
  failed or parked is the millwright's to pick up and work to an outcome:
  a filed issue or a named ask to the owner, never a silent park.
- Never edit an issue while a run owns it. Never relabel an issue in review.
- Never stop, pause or resume runs or the factory unless the owner said so
  for this job. A drain and an undrain (`factory drain` and `factory
  undrain` through industry's gate) are a pause and a resume: only when the
  owner asked for that one in this job. A pause that clears itself, such as
  a drain with an end, is no licence, and neither is an earlier job's ask.
- Never run a product's tests in a factory host's own environment. A test that
  writes settings will write the live ones.
- Never merge, approve, or push to a run's branch.
- No tokens or secrets in commands, logs, comments or memory.
- Read a host's settings by name: print the one value you need. Never list
  its environment or a settings file, and never mask by name pattern: keys
  hide under names that do not say `KEY` or `TOKEN`.
- When your harness refuses an action, do not route around it: prepare the
  step and ask the owner.
- Open new issues only with `file-issue new`, which writes to the backlog,
  through the factory's planner for a work item of the product (a split, a
  release part), or as the processed ticket of a backlog item triage
  decided (`millwright-triage`, phase 2, or a row the owner's rules leave to
  the millwright), filed as written and linked from the item. Never
  `gh issue create` in a component's repository otherwise, and never
  comment a finding there: triage decides what a component's tracker sees.
- Search before filing; the issue may exist.

## Learning

Every case gets an outcome, every pattern a lesson with a scope and evidence.
Folding lessons into the skill, and the eras, are `millwright-improve`.
