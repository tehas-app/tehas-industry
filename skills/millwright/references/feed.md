# Feed the line

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Feed the line

Queue only what one run can finish in one pull request:

- It says what to build, where, and how to tell it is done
  (`millwright-shape`). If not, shape it first, or leave it.
- Every module the work must read or extend is in a deliverable's paths
  (`adapters/tehas/writing-issues.md`), or the run stops on "declared fence
  violated". An unstick of that stop names the exact path to add.
- It does not wait for open work. If it does, block it, do not count it.
- It does not touch the same files as anything running, queued or in review.
- It is not reserved: `reserved is <issue>` exits 1. The list in
  `MW_RESERVED` holds owner-only work, epics and issues held for another
  session; keep to it exactly. A person's hold on GitHub reserves it too
  ("Holds"). An issue in review is always reserved, listed or not: the
  adapter says how to tell. Any other exit is not 1: on 2 the hold was not
  read, so hold the ready until it reads.
- No hold on the line covers it: `mw-mem hold free <issue>` exits 0
  ("Holds on the line"). Any other exit holds the ready.

Run `factory overlap <issue>` before every ready, the requeue of a
stopped issue too, and before naming an issue to the owner as waiting on
their answer: a ready they give on an overlapping issue parks as surely as
one you give. It compares against running cycles, issues already
ready and open pull requests. An issue's paths are the items of its
body's `[paths: ...]` lists, or the backticked paths in its body when it
has no list, leaving out those it marks out of scope and git refs, so a
body that names the files it changes is checked. For an issue a planning turn wrote, the paths are in the plan's Deliverables, not
only the body's prose: read them there and compare those too. On
exit 3 it names none and nothing was compared: compare by hand, or add
the paths to the body and run it again. That line is a no-op, not a pass: it
prints whenever no backticked span reads as a path, which covers a body that
names its files only in prose, one that names them in fenced blocks, and one
whose spans hold a space, a glob or a leading `/`. Before you trust a clean
exit 0, read the body (`gh issue view <n> --json body`) and check the files it
names in prose or in a fence: those were not compared. On exit 1, queue it
behind every
change ahead: `tehas:blocked` with `<!-- tehas:blocked by=<n>,<m> -->` in
a comment, listing each number the output names (`running #n`, `ready #n`
and `pull #n` alike; a pull request number works), and then the ready.
Never ready it bare. On exit 2 nothing was read: hold the ready until it
reads.

A run that stops because the issue is two runs' work is split, and every
note, split or new issue is written as `../millwright-shape/SKILL.md` says.

For an epic, `factory chain <epic>` shows its head: the parts that run or
can start. Parts with no real dependency between them run side by side; a
chain of parts that do depend on each other loses a step each time an older
issue takes the slot, so give its head the adapter's priority mark once its
blockers close.
When the owner asks how an epic is doing, answer from `chain`: what is done,
what runs, what the next part waits for.

A pull request in review that conflicts, whose refresh industry asked for
and the factory declined or did not finish (the adapter says how to tell), is the millwright's to take over once
it has gone `MW_STALE_HOURS` untouched: `factory stale` marks it
`takeover=yes`, and `millwright-brainstorm`, "Conflict takeover", says how,
conflicts only. Where the login cannot push (the chat), name it in the
report with those steps. When the owner asks you to resolve one sooner, merge the default branch into it rather than rebase, as a run
may still push to it; and merge again right before you push, because CI
tests the pull request against the newest default branch, not the one you
merged (#759).

A stacked pull request turns conflicting when the one it sits on lands. Read
the body's stacking line for the base's number, then whether that pull request
merged (`gh pr view <n> --json state,mergedAt`): when the base has landed,
the ask is a retarget, not a re-run. Where the stacking line is missing or the
state was not read, say what was not read and leave the ask as it is:
the pass does not guess which of the two the owner is being asked for.

A draft pull request whose review did not finish may be marked ready by the
millwright only where the factory's notes allow it, and then by cap. One
lane missing (`review-incomplete`), CI green after rerunning failures in
files the change does not touch, a clean merge and the run ended: mark it
ready. Two lanes missing, a security lane missing, lanes that failed on
`ENOSPC`, or an adversarial review cut short: the owner's. The adapter says
what its factory calls lanes and caps.

Do not flood the queue. A long queue of doubtful issues only produces stops.

## Who starts work

tehas 2.0 starts a cycle only on a person's approval: a `tehas:ready` from
an allowed labeller, or `tehas start` from the host on that person's
approval. The millwright's own `tehas:ready` starts nothing, save an epic's
part where the adapter's README says so ("Who starts a cycle"), and the
factory takes it off as an outsider's. So in the chat, whose `gh` is the
millwright's login:

- A stopped issue a person approved, its body unchanged since, is retried by
  industry's hourly millwright run from the host, with `tehas start`, at most
  twice after that approval. Do not label it. Guidance for the retry, or a
  body change, goes to the person: a change to the body ends the approval,
  so the requeue is theirs.
- Anything else that starts work (a new or reshaped issue's first approval,
  a planning session, a refine again after one that failed) is prepared by
  the millwright, then asked of the person in the chat with the issue's
  link. A first approval is asked in the pass's approval digest, never on
  its own.
- In a session of a person's own whose `gh` is an allowed labeller's, a
  ready is that person's approval, given after the checks of "Before any
  ready".

Set the queue's order only with `scripts/queue`: `industry-workshop` sends
its ranking with `tehas order set` on every sync, so never set the order by
hand. A state `scripts/queue` prints (`Running`, `Held`, `InReview`,
`NeedsApproval`) is the queue's own reading, not evidence of who holds a
ticket: before you say a person or a session holds one, or that it waits
on an approval, confirm it from the issue's labels and its label events
(who added or removed which, and when). `tehas:blocked` is still set by
hand, with its `by=` marker, when an issue must wait for another; the queue
reads it and does not start the issue before its blockers close.

Keep the line full. When nothing shaped is left, shape the next work in the
same pass: the open epics' parts, true backlog items, industry's cycle
findings, bug tickets. When there is nothing left to shape either, the idle
time goes to an audit (`../millwright-audit/SKILL.md`), which files work for
later.
