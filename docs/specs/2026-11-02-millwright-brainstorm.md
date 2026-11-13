# Spec: millwright unblocks with brainstorm

**Status**: Approved by the owner 2026-11-02, built under #330. Builds on the
millwright skills in `skills/` and the adapter in
`skills/millwright/adapters/tehas/`.

## Purpose

The team's `brainstorm` skill
(`trail-openers/mad-skillz`, `skills/brainstorm/SKILL.md`) has been
unblocking issues well in sessions with a person. Its Verify mode checks an
issue against the rules a pi-rukas cycle stops on, and its memory (`vipune`)
carries what earlier talks decided.

This spec gives the millwright that skill, to work on stuck and abandoned
tickets on its own. Its idea is to find good ways to unblock: a better issue,
a decision taken, a conflict resolved. It is not a second fixer.

## Decided by the owner, 2026-11-02

- **Eager.** Brainstorm is the millwright's first tool for troubleshooting,
  not a last resort. It runs on the first stop of a run, not after two.
- **Optimistic.** The millwright answers brainstorm's own questions (its
  `ASK` items) and takes low-risk suggestions and workarounds itself. It does
  not wait for the owner.
- **The line** between what the millwright decides and what it asks:
  - It decides: narrowing scope to the part that is clearly right, splitting
    off the doubtful half and blocking it on the first, adding a missing test
    or doc path to a deliverable, correcting a false claim in place, choosing
    the smaller of two designs, choosing the option closest to what the code
    does today.
  - It asks (`mw-mem ask add`): anything under the repository's `AGENTS.md`
    hard rules or brainstorm's rule 7 (`.github/`, `.pi/`, `CODEOWNERS`,
    `agents.json`, the gate, `AGENTS.md`), a schema or public interface
    change, removing or changing behaviour users rely on, security, and the
    same stop twice after one of its own decisions.
- **Abandoned** means untouched for 12 hours in one of three states: an open
  issue with no run, a pull request stuck in review, or an issue waiting on a
  question.
- **Takeover.** The millwright may take over a pull request that the factory's
  refresh does not take, and only to resolve its conflicts.

## What changes

### 1. The rules come in as a sibling skill

A new `skills/millwright-brainstorm/SKILL.md`, written in the millwright's
own words from the upstream file (this repository's commits count as
public, the upstream is private), with its source and commit named at the
top. The chat installs it. It keeps:

- Verify mode and its report shape (`FIX`, `ASK`, `OK`).
- The nine rules. Where a rule repeats the adapter's `writing-issues.md`, the
  skill points there; where they disagree (the upstream says the planner
  parses `## Acceptance criteria`, `writing-issues.md` says `/work` parses no
  heading: both are true, for different stages), the skill says which applies
  to a planning session and which to a direct build.
- The `vipune` memory: search before acting, add after deciding. When
  `vipune` is not on the machine, carry on without it, as upstream says. It
  sits beside `mw-mem`, not in place of it: `mw-mem` holds cases and
  outcomes, `vipune` holds what the team decided, shared with people's own
  brainstorm sessions.

It drops the conversation (one question at a time to a person) and the line
"Never file an issue, edit one, start a cycle or apply a label without the
person's say-so". In its place: the millwright answers each `ASK` itself on
the low-risk side of the line above, and asks the owner on the other.

### 2. When it runs

- **A stopped run.** In the pass's "Unstick a stopped run", after
  `park-evidence` and `recall`, before choosing change, wait, retry or leave.
  `park-evidence` says why this run stopped; Verify says what else in the body
  will stop the next one. Both feed the one change to the issue.
- **Abandoned work.** The three states below, found by the sweep.

### 3. Finding abandoned work

`industry status` gains a reason, `stale`, beside `park`, `idle`, `health`
and `disk`, with no model call, as today. The decision is a pure function in
Rust, `industry-millwright stale` (`crates/millwright/src/stale.rs`), with
its own tests; the adapter's `factory stale` calls it, over SSH or MCP
reach alike, as it reads only GitHub.

A ticket is stale when it has had no touch but the millwright's for 12
hours: comments, labels, reopening, assignment, cross-references, the last
edit of its text, and for a pull request commits, reviews, draft changes and
force pushes. The candidates are the open issues with `needs-human-attention`
or `tehas:question` and no open pull request, and the factory bot's pull
requests from a cycle's branch; an issue a run owns is never stale. The
millwright's own touches do not reset the clock when `MW_MILLWRIGHT_LOGIN`
names it; the chat sets it from `TEHAS_MILLWRIGHT_LOGIN`. A ticket whose
last 50 touches are all the millwright's is left out, as its last other
touch cannot be known. `MW_STALE_HOURS` (1 to 720, default 12) sets the
hours; a malformed value exits 78. `mw-mem ask stale` lists the asks as
old.

| State | What the millwright does |
| --- | --- |
| Open issue, no run | Verify, then shape it (`millwright-shape`), settle its `ASK` items, and queue it if the grant allows; otherwise ask the owner in the chat with the link. Reserved issues are left alone, as today. |
| Pull request stuck in review | Read why: failing checks the fixer does not take, review findings nobody answers, or a conflict. A conflict the refresh will not take is a takeover (below). Anything else: one comment on the pull request naming the cause and the smallest fix, or a follow-up issue for the left-over work through the planner. A change it may not make is an ask. |
| Waiting on a question | An open `mw-mem ask`, or a question in the issue nobody answered. On the low-risk side: take its own suggested answer, record it with `mw-mem ask answer`, write it as a decision, move on. On the owner's side: keep it open and list it as overdue in the hourly report. |

### 4. Writing a decision

Each decision the millwright takes goes in the issue as "Use X, not Y,
because Z", under one section, `## Decisions by millwright (YYYY-MM-DD)`, so
the owner can find and overrule all of them in one read. Without the grant
that section is in the body, then the requeue. Under `MW_GRANT=millwright` a
body change ends the person's approval and a requeue after a park is the
person's (adapter README, "Grant mode"): the millwright makes the change and
hands the issue to the owner in the chat with its link and its decisions.
Guidance that changes no scope or fact may go in the grant's `action=change`
comment where the adapter says it reaches the cycle.

Each decision is also: in the hourly chat report, one line; in `vipune`; and
in `mw-mem act`, so the case's outcome later says whether it held.

### 5. Takeover of a conflicting pull request

When: the pull request has had no activity for 12 hours, no run owns the
issue, it conflicts with the default branch, and the refresh does not take it
and is not queued to. Industry asks for a refresh while it conflicts, and
again at least every 10 minutes; the factory starts it on its next poll. A refresh takes drafts and
handed-off pull requests alike (tehas#821). The takeover reads industry's
refresh asks: the pull request still conflicts at a head where the factory
took or declined industry's ask `MW_STALE_HOURS` ago or more
(tehas-industry#1042).
Not when another open pull request closes the issue: that one carries the
work. Check all of it again right before pushing.

Once only (#337): `factory stale` says on each line whether the millwright
acted since anyone else touched the ticket (`mw=`). Such a ticket waits on
someone else. The pass lists it and does not act again, and the sweep does
not count it as a reason for a pass.

How: the route that already worked (#857 for #852), since pushing to a
cycle's branch has been refused by the harness. It is called a conflict
takeover, apart from `factory takeover`, which moves a stopped run's work
with no pull request. A new branch `unblock/pr-<n>` from the pull request's
head, the default branch merged in (merge, never rebase or force
push), merged again right before the push (#759), a new pull request that
closes the issue, and a comment on the old one saying what was taken over,
why, and where it went. The millwright's own login opens it.

Scope: conflicts only. No change to failing checks or review findings: that
is the fixer's. Nothing under rule 7's paths. Never merge or approve, never
relabel the issue. A conflict in a protected path, or one whose resolution
needs a choice about behaviour, is an ask.

Each takeover is a case (`mw-mem case add`, signal `takeover-conflict`), and
its outcome (merged, closed, stuck again) is recorded on a later pass.

It needs a login that can push a branch: a session of the owner's. The
chat's app has no write to a factory's code (spec 2026-10-29), so in the
chat the takeover is named in the report with its steps, as an ask.

### 6. What changes in the existing skills

- `millwright/SKILL.md`: the pass runs brainstorm's Verify in "Unstick a
  stopped run"; a new step, "Abandoned work"; the sweep's `stale`; the
  settings; a conflicting pull request the refresh will not take is the
  millwright's once stale; decisions and overdue asks in the report. The
  hard rule "Never ... push to a run's branch" stands: the takeover pushes a
  new branch.
- `millwright-shape/SKILL.md`: a shape starts from the Verify report.
- The adapter's `README.md`: how to tell a pull request the refresh will not
  take, and `stale` over MCP.
- `references/learning.md`: decisions and `takeover-conflict` as data.

## Non-goals

- The millwright does not hold a conversation. Brainstorm's talk mode stays
  with people.
- It does not fix failing checks or answer review findings on a branch.
- It does not change a factory's settings, the gate, or tehas.
- No new route for creating issues: a product's issues still go through the
  planner, findings through `file-issue`.

## Anti-goals

- A queue full of issues the millwright decided too boldly. A decision that
  parks twice goes to the owner and becomes a lesson.
- Hidden decisions. Every one is visible in the issue and the report.
- Tickets kept looking fresh by the millwright's own activity.

## Left open

- `vipune` is not installed in the chat's container. There the skill carries
  on without it, and only `mw-mem` records the decisions, until the owner
  decides whether the chat shares the team's store.
- The chat cannot push, so a conflict takeover there waits for the owner.
  Giving the chat's app Contents write would change the 2026-10-29 rule that
  the millwright never develops; that is the owner's call.
