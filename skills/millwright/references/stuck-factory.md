# A factory reported stuck

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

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

1. Read what each issue in line waits on. The landing page lists the blockers
   when the factory's tehas says them; when it does not, `factory decisions`
   (the dispatcher's `wait`, `skip` and `hold` lines) does.
2. Clear what the grant lets you: a blocker that has closed, a stale block,
   a part that can be queued in its place ("Feed the line").
3. A blocker that is the owner's approval goes in the pass's approval
   digest ("One approval digest a pass"), not in an ask. For each other
   blocker left, the step only a person can take, as one ask per
   issue: `mw-mem ask add <issue> "<blocker and the one step the person has to take>"`,
   with the issue's link in the report. Once per blocker: an open ask for
   the issue already says it, so do not add a second. Then one report line
   for the factory: stuck, since when, and how many asks wait.

A stuck factory is never fed with work that waits on the same blockers.
