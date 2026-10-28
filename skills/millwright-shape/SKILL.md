---
name: millwright-shape
description: Use when an issue must be written or rewritten so a factory's run can finish it - a resume note after a stop, a scope note for a release part, a split of work that is two runs, a new issue from a finding or the owner's ask, or the factory's own improvement proposals to triage. Called by the millwright pass, millwright-release and millwright-improve. Needs the millwright skill's settings and scripts.
---

# Millwright: shape an issue

A run builds what the issue says, no more. Most stops are an issue that says
too much, too little or something untrue. This skill is how the millwright
writes issues a run can finish. Run every script from `../millwright/scripts/`
with `MW_FACTORY=<factory>`. The adapter's `writing-issues.md` and
`planning.md` hold the factory's own rules; read them first.

## Before writing anything

- `mw-mem recall <cap or topic>`: the lessons in scope and how earlier notes
  ended.
- Check each claim where the run will see it: the default branch, not a
  local checkout. A file a note names must exist; a branch a note says is
  kept must be on the forge. A blocker the note waits on must have its
  files on the default branch, not only be closed: closed work can be
  reverted. The run's intent check parks a body that
  contradicts itself or the code.
- The factory's constraints, from the adapter: what may not grow (tehas: the
  bash ceiling, so new logic goes into Rust), what moves together (tehas: the
  Rust dispatcher beside `libexec/dispatch`), what is protected.
- Never edit an issue a run owns (the adapter says how to tell), and never
  relabel one in review.

## A resume note, after a stop

Append, do not rewrite, for the first round or two:

```
---

## Resume note (YYYY-MM-DD)

<what the last run found, in one or two sentences>. <the one decision or
fact it lacked>. <what to do differently>. Start from the default branch.
```

- Say what was right in the last run, so the next one keeps it.
- One choice made where the issue offered two; the planner makes every
  alternative mandatory.
- After two rounds of notes, replace the body with one short spec; the edit
  history keeps the old text. Contradicting notes run explore out of time.
- Then the adapter's requeue: take off the stop labels, apply the approval
  again. A requeue needs a changed body.

## A scope note, for a release part

Add a `## Scope for <version> (#<tracker>)` section: the files that exist,
the choice made, the factory's constraint that applies (the ceiling's room),
and "no schema change" or the kind's equivalent (`millwright-release`).

## A split, when the issue is two runs

Two runs' work: it ran out of time twice, or it needs code in two languages
with tests on both sides (a Rust function, its verb and the shell glue is two
issues: Rust first). Split it.

1. Replace the issue's body with the first half only, written as the issue
   to file, and one line saying the rest is in the edit history. Name what
   the planner cannot find in the repository (a document's fields, an answer
   shape). The planner plans what the body says; a request beside the old
   text, or a reply, does not narrow it.
2. Plan it with the factory's planner where the adapter has one (tehas:
   `tehas:plan`, `planning.md`). One planning turn runs at a time.
3. Read the draft. If it is the half asked for, tick **File this plan**; if
   not, rewrite the body, not a reply. A turn that fails inside the planner
   is rerun with a reply.
4. End the session (an open session holds its issue), queue the issue the
   planner filed, and rewrite the original as the second half, blocked on it.

Without a planner, write both halves by hand, the second blocked on the
first.

## A new issue

- A finding about a component (a bug, a gap) goes to the backlog with
  `file-issue new`, never straight into a component's tracker.
- A work item of the product goes through the planner as above, from an
  issue that holds only what to build.
- When the owner asks for a ticket, file it where the owner says.
- Size: one behaviour change, about one or two code files, one test file,
  one manual page. Larger is an epic of parts chained with blocks.

## The factory's improvement proposals

Triage them in the 3-hour review (`millwright-improve`), where the adapter
says the factory files them. For each open one, check its evidence against
the memory's cases and the default branch, then:

- **already fixed**: close it, naming the commit;
- **a duplicate**: add what it adds to the older issue and close it;
- **a single bug or chore in this repository**: fix what cannot pass (a test
  file that does not exist, a check no run can make), block it on anything
  touching the same files, and queue it;
- **anything else** (both sides of a boundary, a feature, a setting): list it
  for the owner with a one-line verdict.

Record each verdict with `mw-mem act <issue> triage "<verdict>"` and the
period's tally with `mw-mem observe loop-triage`. Proposals that name files
that do not exist, or overlap what the passes already learned, are a finding
about the loop: file it with `file-issue`.

## Record it

`mw-mem act <issue> <body|split|file|triage> "<what changed>"`, and the
case or lesson as the pass says. A shape that held twice is a lesson; fold
it into the adapter's `writing-issues.md` in the next review.
