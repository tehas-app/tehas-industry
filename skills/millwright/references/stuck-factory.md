# A factory reported stuck

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

It is also read on its own, with no pass, when a person asks about a
factory's queue or a stopped run: start at "A person's question".

## A person's question

"Why does factory X sit idle with free slots", "why is issue N stuck" and
"why did this run stop" are answered from the factory, through this skill's
scripts. Not from industry's or tehas's source: the source says what could
hold an issue, the factory says what does. Do not guess a command; every one
is in `references/tools.md`.

1. Settings first. Run each script with `MW_FACTORY=<factory>`; one that
   exits 78 names a missing setting (`references/setup.md`). Read the
   adapter's `README.md` "Words" section for what the factory calls things.
2. Where the factory stands: `scripts/industry status`, then
   `scripts/factory status`. A factory `held`, `unreadable`, `stale` or
   short of `disk` answers the question already (`references/down.md`).
3. Why nothing starts: `scripts/factory blockers` first. It names each issue
   that only a person can free and that holds others, with those. Exit 0 does
   not mean that the factory can start: a line where every issue waits for
   approval, and none holds another, has no dead end. Exit 2 is a queue that
   was not read, never one that moves. So go on, whatever it said:
   `scripts/factory decisions 50`, and the approvals that are open
   (`references/approvals.md`). Each `wait`, `skip`
   and `hold` line names its issue and reason. Then
   `scripts/mw-mem hold list` for holds on the line (`references/holds.md`)
   and `scripts/mw-mem ask open` for what waits on a person. One read each:
   do not poll the dispatcher or its lock for a change.
4. Why a run stopped: `scripts/factory park-evidence <issue>`, and the cause
   in the adapter's `parks.md` (`references/unstick.md` says how to read it).
   A cause none of them names goes to `millwright-diagnose`.
5. Answer with each issue in line and what it waits on, and the one step
   that clears it. Change nothing unless the person asks; when they do, the
   steps below and "Who starts work" apply as in a pass.


## A factory reported stuck

Industry's loop reports a factory stuck when it has room by its own caps,
issues in line and every slot it could use, and has started nothing for
longer than its pool's `stuck_after` (1800 s unless the pool sets it). It
is said once in the loop's journal (`<factory>: stuck: ...`), shown in
industry's `industry status` as `(stuck <n> s: nothing started)` and on the
landing page beside the factory, and cleared on its next start (`<factory>:
no longer stuck`). Stuck is not held: nothing industry decides keeps the
factory from starting. Every issue in line waits on something.

On a stuck report, in that factory's pass:

1. Read what each issue in line waits on. `factory blockers` says when the
   factory is paused, which a person ends, and quotes what the factory says holds
   its starts. For a drain that line names `tehas limit clear`, the command that
   ends it, and a person gives it. Issues that wait behind one that goes first and
   does not start are free once that one starts: read why in `factory decisions`.
   An issue that names too much gets a `[paths: ...]` list of its own. It names each issue that only a person can free and that holds others, and for issues that wait
   on each other a circle and the one link to cut. A person cuts that link, and
   a person removes a link that stays: ask, do not cut. The links it says a
   later sync takes back need nothing. An issue it names for its stopped pull
   request goes by your own steps first (`references/stuck-pull-requests.md`).
   What it does not name may still wait for a person. The landing page lists the blockers
   when the factory's tehas says them; when it does not, `factory decisions`
   (the dispatcher's `wait`, `skip` and `hold` lines) does.
2. Clear what you may: a blocker that has closed, a stale block,
   a part that can be queued in its place ("Feed the line").
3. A blocker that is the owner's approval goes in the pass's approval
   digest ("One approval digest a pass"), not in an ask. For each other
   blocker left, the step only a person can take, as one ask per
   issue: `mw-mem ask add <issue> "<blocker and the one step the person has to take>"`,
   with the issue's link in the report. Once per blocker: an open ask for
   the issue already says it, so do not add a second. Then one report line
   for the factory: stuck, since when, and how many asks wait.

A stuck factory is never fed with work that waits on the same blockers.
