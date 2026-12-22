---
name: millwright-brainstorm
description: Use first, eagerly, whenever a factory's work does not move - a run stopped, the sweep says stale (an issue, a pull request or an ask untouched for MW_STALE_HOURS), or an issue is about to be queued again. Checks the issue against what stops a run, settles its open questions with the safest choice instead of waiting, takes over a conflict the refresh declined, and records each decision where the owner can overrule it. Needs the millwright skill's settings and scripts.
---

# Millwright: unblock with brainstorm

This is the team's `brainstorm` skill (trail-openers/mad-skillz,
`skills/brainstorm/SKILL.md`, as of 57540ddd399a), turned around for the
millwright. Brainstorm talks an idea through with a person and asks them what
only they know. The millwright has no one to ask in a pass, so it answers
those questions itself, on the safe side, and says what it chose. Its idea is
to find good ways to unblock: a truer issue, a decision taken, a conflict
resolved. It is not a second fixer and it writes no product code.

Run every script from `../millwright/scripts/` with `MW_FACTORY=<factory>`.
The adapter's `writing-issues.md` and `planning.md` hold the factory's own
rules, and they win where they are more exact than this file.

## When

Eagerly. Do not wait for a second stop.

- **A run stopped:** in the pass's "Unstick a stopped run", after
  `park-evidence` and `recall`, before choosing what to do.
  `park-evidence` says why this run stopped; Verify says what else in the
  issue will stop the next one. Both feed the one change you make.
- **The sweep says `stale`:** `factory stale` names each ticket nobody but
  the millwright has touched for `MW_STALE_HOURS` (12 unset), and
  `mw-mem ask stale` each ask as old. See "Abandoned work".
- **Before any requeue or ready** of an issue the factory ran before.

## Remember

`vipune` holds what the team decided in its own brainstorm talks. Run it from
a checkout of `MW_REPO` so it reads that project's memory. Without `vipune`
on the machine, carry on without it.

- Before acting, search two or three ways by topic:
  `vipune search "<topic>" --no-hybrid --recency 0.0 --limit 5 --no-touch --json`.
  A memory can be out of date: check it against the default branch before
  you rely on it.
- After a decision: `vipune add "<the decision, its reason, the issue
  number>" --memory-type fact`. Replace a wrong one with `--supersedes <id>`.

The store is shared by the team: nothing private, no tokens, nothing about a
person. `mw-mem` stays the millwright's record of cases and outcomes;
`vipune` is where the team will find what was decided.

## Verify

Read the issue's body (`industry-millwright issue <n> --body`) and check it
against each rule below, on the default branch, not a local checkout. The chat
has no login that reads files: a public repository is cloned without one, and
of a private one no verb gives a file. There, a claim that only the code
settles is never `OK`: name it as not checked, and ask a person to check it.
Write the report for yourself, blocking items first:

```
FIX  Acceptance criteria: the list sits under subheadings, so it is not read.
FIX  Deliverable 2: `src/old_name.rs` is not on the default branch.
ASK  Should a closed deal stay on the board?
OK   Title, size, out of scope.
```

`FIX` is a change you can make. `ASK` is a choice brainstorm would ask a
person; "Settle the asks" says who makes it. Say whether you checked for a
planning session (rules 1, 2, 3, 6, 7, 9: the planner finds the rest) or a
direct build (every rule).

## The rules

Each one is here because breaking it stopped a run.

1. **Title.** A conventional-commit type and a short summary: `fix:`,
   `feat:`, `chore:`, `docs:`, `test:`, `refactor:`, a scope allowed.
2. **One outcome, one pull request.** About one or two code files, one test
   file, one manual page. Larger is split: plan the first part, list the rest
   under `Later parts` (`millwright-shape`, "A split").
3. **Done, in a form the planner reads.** `## Acceptance criteria` or
   `ACCEPTANCE CRITERIA:`, bullets or numbers straight under it. A subheading
   or a sentence there reads as nothing, and the planning turn fails.
4. **Deliverables with exact paths.** Numbered, each ending `[paths: `a`,
   `b`]`, ` (new)` after a new file. The tests and manual pages too: a run
   that changes a file the issue does not name is fenced out.
5. **Out of scope** by path. A fence that matches a path a deliverable
   creates stops the run after the work is written.
6. **Decisions, not options.** "Use X, not Y, because Z." No "maybe",
   "either", "TBD". An `Open points` `[CRITICAL]` item stops the run unless it
   is marked `[RESOLVED]`.
7. **Work a run may not do.** Nothing under `.github/` or `.pi/`, no
   `CODEOWNERS`, `agents.json`, verify command, gate script or `AGENTS.md`.
8. **Every claim true today.** Each file, function and line is on the
   default branch now. Work already there is named with its commit, and
   nothing is planned for it.
9. **It stands on its own.** What the run needs is in the title and body,
   unless the adapter names a comment that reaches it.

## Settle the asks

Decide, do not wait. For each `ASK`, take the choice that is easiest to undo,
closest to what the code does today, and smallest. These are yours:

- narrowing the scope to the part that is clearly right;
- splitting off the doubtful half and blocking it on the first;
- adding a missing test or doc path to a deliverable;
- correcting a false claim in place;
- choosing the smaller of two designs.

These stay the owner's, as an ask (`mw-mem ask add <issue> "<question and
choices>"`):

- anything under the repository's `AGENTS.md` hard rules, or rule 7's paths;
- a schema or public interface change;
- removing or changing behaviour users rely on;
- security;
- the same stop twice after a decision of yours.

## Write a decision

Every decision goes in the issue as "Use X, not Y, because Z", under one
section the owner can read and overrule at once:

```
## Decisions by millwright (YYYY-MM-DD)

- Use X, not Y, because Z.
```

Then the factory's route for a changed issue (`millwright-shape`, the
adapter's README). A body change ends the person's approval: make the
change, then hand the issue to the owner in the chat with its link, one line
for each decision.

Each decision also gets a line in the next hourly report, `mw-mem act <issue>
decide "<the decision>"`, and a `vipune add`.

## Abandoned work

`factory stale` prints one line per ticket, oldest first. Leave a reserved
issue alone, as ever.

Act on a line once. Your own touches do not reset the clock, so a ticket you
acted on stays stale until someone else moves it. `mw=<ISO>` on a line says
you acted since anyone else touched it: do nothing more to it, no second
comment, hand-over or takeover. List it in the report with what it waits on.
Act again only when `mw=-`: someone touched it since, so read what they did
first: the paragraph under the table says with what.

| Line | What to do |
| --- | --- |
| `stale issue #n` | It stopped or asks a question, and nobody moved it. Verify it, settle its asks, shape it, and queue it as the pass would. Where only the owner can start it, hand it over with its link. |
| `stale pull #n ... takeover=yes` | It conflicts and its refresh did not land: industry asks for one while it conflicts, and the factory declined it or would have taken it by now. Take it over ("Conflict takeover"). |
| `stale pull #n ... also=<m>` | Another open pull request closes the same issue: a takeover's or a person's. It carries the work. Leave this one, and name both in the report. |
| `stale pull #n ... closed=yes` | Its issue is closed: the work landed another way, or is not wanted. Nothing to take over. Ask a person to close the pull request, naming the issue and what closed it. |
| `stale pull #n ... takeover=no` | Find why it does not move: failing checks the fixer does not take, review findings nobody answered, a draft whose review did not finish (the pass's "Stuck pull requests"). Leave one comment on it naming the cause and the smallest fix, or a follow-up issue for the work left over through the planner. A change you may not make is an ask. |
| `mw-mem ask stale` | An ask nobody answered for the hours. On your side of the line: take your own suggested answer, `mw-mem ask answer <id> "<answer> (millwright, unanswered for <hours>h)"`, write it as a decision, and act. On the owner's side: keep it, and list it as overdue in every hourly report. |
| `mw-mem ask stale`, a line in brackets | An issue whose last ask is settled but which still waits: it carries `needs-human-attention` or `tehas:question`, or nothing changed on it since the answer. Read its comments (`industry-millwright issue <n> --comments`). Where a person's decision is still owed, ask again (`mw-mem ask add`); where the answer was to leave it, say in the report that a standing owner decision holds it, with the ask's id. Never report it as handled. |

`by=` says who touched it last. When it is the factory's bot, the run left it
there; when it is a person, read what they said first. On an issue, use
`industry-millwright issue <n> --comments`. No verb gives the comments of a
pull request or the text of its reviews, only their verdict (`industry-millwright
change <n>`): name the person and the link, and ask what was said.

## Conflict takeover

Only to resolve a conflict, and only on a `takeover=yes` line with
`mw=-`: the pull request conflicts, industry asked for its refresh at this
head, and the factory took or declined that ask `MW_STALE_HOURS` ago or more
(`industry status --json`, read through `MW_GATE`), no run owns the issue,
no refresh is queued and no other open pull request closes the issue.
Without `MW_GATE`, `factory stale` marks no pull request and says so on
standard error. Read the line again from `factory stale` right before you push.

It needs a login that can push a branch to `MW_REPO`: a session of the
owner's. The chat's app has no write to a factory's code, by design. There,
name the pull request in the hourly report as a takeover waiting for the
owner, with these steps and the link, and record it as an ask once.

1. In a checkout of `MW_REPO`, fetch, and make a new branch
   `unblock/pr-<n>` from the pull request's head. Never push to the run's own
   branch.
2. Merge the default branch in. Never rebase, never force-push.
3. Resolve each conflict to keep both sides' intent. If a side cannot be
   kept without a choice about behaviour, or the conflict is in rule 7's
   paths, stop: delete the branch and ask the owner.
4. Run the project's gate on the result. A failure the conflict did not
   cause is not yours to fix here: say so and stop.
5. Merge the default branch again right before you push: CI tests against
   the newest one (#759). Push the new branch.
6. Open a pull request from it that closes the issue, saying it carries the
   run's commits and the merge, and comment on the old one with the link.
   The old one closes when the new one merges.

Never merge or approve either, never relabel the issue, and touch nothing
but the conflicts. Record it: `mw-mem case add <issue> takeover-conflict
"<what conflicted>" "<new pr>" "<evidence>"`, and its outcome on a later pass.

## Never

- Hold a conversation: brainstorm's talk mode is for people.
- Fix failing checks or answer review findings on a branch: that is the
  fixer's.
- Change a factory's settings, the gate, or the factory itself.
- File an issue any way but the ones the pass's hard rules name.
- Touch a ticket only so it looks fresh: your touches do not reset the
  clock when `MW_MILLWRIGHT_LOGIN` is set, and leave noise when it is not.
