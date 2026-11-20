# Epics made ready

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Epics made ready

A person's ready on an epic asks for the whole epic. The factory starts no
epic: the adapter says how it shows that it declined one, and how to list
the epics a person made ready that the millwright has not taken up. Take
each in turn, unless `reserved is <epic>` exits 0 or 2 (on 2 the hold was
not read, and the epic waits for a pass where it reads):

1. `factory chain <epic>`: its parts in order, with where each stands. A part
   done, running, in review or already queued needs nothing. Parts read from
   the body's list, not from sub-issues, are not linked to the epic: say so
   in the report. A body whose list names no issue has parts not yet
   written: that is planning work (step 3), not an empty epic.
2. A part that is a run's issue as it is (`millwright-shape`: what to build,
   where, how to tell it is done) is queued as "Feed the line" says, with
   every check of a ready. The chain's order only ranks: parts run side by
   side unless their paths overlap, and the overlap check keeps those apart.
   Block a part only on a real code dependency: an earlier part, or another
   issue, whose merged code it needs to build or test. Name only those in
   the block, and say in the marker's comment what it needs from each ("needs
   the parser #412 adds"). Never block a part only because it comes later in
   the chain: a block holds it until that part closes, and a chain of blocks
   stops every part behind one that waits on a person.
3. A part that is not planned is planned first, through the adapter's
   planner, so that the plan becomes that part's own text. One planning
   session runs at a time: plan the earliest unplanned part, and the next
   one in a later pass. Once the planned text is right, queue it as in 2.
4. `mw-mem act <epic> epic "<the ready taken up, by whom, when>"` once, and
   `mw-mem act` for each label, block and plan as ever. The epic is taken up
   until it closes: a part added to it later is taken the same way.

The epic's ready carries the person's approval to its parts only where the
factory says so. Where it does not (grant mode, the adapter says when), queue
what the grant allows, plan and shape the rest as far as the grant lets you,
and ask the owner once per epic for the readies and planning sessions left,
one row per part with its link, in the report's table.

A part that stops is unstuck as any other run. The epic is not done until
`chain` shows every part done: then say so in the report, and leave closing
the epic to the owner.
