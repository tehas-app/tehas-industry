---
name: millwright-improve
description: Use on a schedule (every few hours, and every six hours for eras) or before a handover, to measure how a factory's runs are going per agent version and to improve the millwright skill from what the passes recorded - fold lessons that held into the adapter, filter noise from the watch, fix wrong guidance, add missing tools - as one reviewed pull request. Needs the millwright skill's settings and scripts.
---

# Millwright: measure and improve

The passes record cases, actions and lessons in the memory. This skill turns
that record into a better skill, and measures the factory between versions.
Run every script from `../millwright/scripts/` with `MW_FACTORY=<factory>`.

## Eras, every six hours

1. `factory eras`. If a new image tag appears, map it to the agent's commit the
   way the adapter says.
2. `mw-mem observe eras "<one line per era>"`.
3. Compare with the last eras observation: `mw-mem observed eras 2`.
   Report runs, pull requests, rate and median minutes per version. Compare
   caps, not only rates: eras ran different issues.

## Review the skill

1. **Read the record of the period.** `mw-mem stats`, `mw-mem export 1`,
   recent cases and actions, `observe` rows with key `skill-gap`, and the
   watch's events. With more than one factory, also `mw-mem stats
   --by-trait` (outcomes per trait across the industry) and `mw-mem widen`
   (factory lessons that held in a second factory).
2. **Look for:**
   - lessons seen twice or more that are not in the skill yet;
   - a trait whose outcomes are worse than the industry's: read its cases,
     and its lessons in `recall`, for what the passes keep missing;
   - a lesson `widen` lists: add it again at the widest scope that is true
     (the trait the two factories share, else the industry, else global)
     and retire the narrow one;
   - a watch line that was noise twice: filter it in the adapter's `follow`;
   - guidance that was wrong in the field, or a step the passes repeated by
     hand: fix the text, or add a tool;
   - a mistake the passes made twice (a wrong id, a wrong check): make the
     tool catch it.
3. **Change it in a worktree of its own**, branched from the default branch,
   never in the checkout the passes run from. A trait lesson that held twice
   goes in `../millwright/traits/<key>-<value>.md`, a new file for the first
   one of its trait (`../millwright/traits/README.md`). Write it generic: no
   installation's names, hosts, repositories or issue numbers. Run
   `scripts/test.sh`, and the repository's gate. Commit, push and open one
   small, focused pull request. If an earlier review's pull request is still
   open, add to it instead.
4. **Triage the factory's own improvement proposals**, where it files them
   (the adapter says how to find them). For each open one, check its evidence
   against the memory's cases and the default branch, then:
   - **already fixed**: close it, naming the commit;
   - **a duplicate**: add what it adds to the older issue and close it;
   - **a single bug or chore in this repository**: fix what cannot pass (a
     test file that does not exist, a check no run can make), block it on
     anything touching the same files, and queue it;
   - **anything else** (both sides of a boundary, a feature, a setting):
     list it for the owner with a one-line verdict.
   Record each verdict with `mw-mem act <issue> triage "<verdict>"` and the
   period's tally with `mw-mem observe loop-triage`. Proposals that name
   files that do not exist, or overlap what the passes already learned, are
   a finding about the loop: file it with `file-issue`.
5. **Merge only as the owner allows.** Some harnesses refuse a merge an agent
   asks for; then leave it to the owner and say so.
6. Mark the folded lessons `adopted`. Report the pull request and a few lines
   on why, or one line if nothing was worth changing.

## How the memory learns

`../millwright/references/learning.md`: what makes the data good, how to pick
a lesson's scope, and how to hand over.
