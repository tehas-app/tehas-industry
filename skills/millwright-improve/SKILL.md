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
   Read the failing scores too, beside the stopped runs: `industry-mcp
   failing-scores --repo <factory>`, the groups of failing, checked scores
   of merged cycles, costliest first (`../millwright/references/tools.md`).
   Exit 78 means the industry scores nothing; report "not scored" and go
   on.
2. **Look for:**
   - lessons seen twice or more that are not in the skill yet, those whose
     topic starts `cruft-` for `../millwright-disk/cruft/`;
   - a trait whose outcomes are worse than the industry's: read its cases,
     and its lessons in `recall`, for what the passes keep missing;
   - a lesson `widen` lists: add it again at the widest scope that is true
     (the trait the two factories share, else the industry, else global)
     and retire the narrow one;
   - a watch line that was noise twice: filter it in the adapter's `follow`;
   - guidance that was wrong in the field, or a step the passes repeated by
     hand: fix the text, or add a tool;
   - a mistake the passes made twice (a wrong id, a wrong check): make the
     tool catch it;
   - a failing-scores group whose cycles share a cause in the skill or a
     trait file (a stale instruction, a step that invites extra tests or
     padding): read the cycles it lists before you believe it, then fix the
     text, the costliest group first. A score alone changes nothing: the
     change rests on what you read in the cycles, and the pull request says
     so without quoting their reasons, which stay in the passes and the
     backlog.
3. **Change it in a worktree of its own**, branched from the default branch,
   never in the checkout the passes run from. A trait lesson that held twice
   goes in `../millwright/traits/<key>-<value>.md`, a new file for the first
   one of its trait (`../millwright/traits/README.md`). A change to a step of
   the pass goes in that step's file under `../millwright/references/`, not
   in the pass's `SKILL.md`, which every pass reads whole and stays a short
   core (its "Reading this skill" names each file). Write it generic: no
   installation's names, hosts, repositories or issue numbers. Run
   `scripts/test.sh`, and the repository's gate. Commit, push and open one
   small, focused pull request. If an earlier review's pull request is still
   open, add to it instead.
4. **Triage industry's cycle findings** (`tehas:improvement`), as
   `../millwright-shape/SKILL.md` says.
5. **Merge only as the owner allows.** Some harnesses refuse a merge an agent
   asks for; then leave it to the owner and say so.
6. Mark the folded lessons `adopted`. Report the pull request and a few lines
   on why, or one line if nothing was worth changing.

## In the chat

`industry-workshop` asks for the review on its own clock (`MW_IMPROVE_HOURS`).
The chat never pushes, and its memory stays in its container, so there:

- Run steps 1, 2 and 4 as above.
- In place of step 3, put each change worth making in the backlog, where
  the owner's own review reads it. `file-issue search "Skill review:
  <factory>"` first. When that exits 78 (no `MW_BACKLOG`), search the
  backlog with `gh issue list -R <backlog> --search "Skill review"` and say
  in the report that you did. With several open items of that title,
  comment on the one updated most recently and name it in the report. Before
  writing a change, search its own words too: an item may carry it already.
  With an open item, comment on it in the
  backlog with only what it does not say yet (`file-issue comment <item>
  <body-file>`); with none, file one with
  `file-issue new <the skill's component> low "Skill review: <factory>"
  <body-file>`. A line per change: what to change, where in the skill, and
  the cases or lessons that show it. Nothing new: no comment.
- Skip step 5, and mark no lesson `adopted`: nothing was folded. Report the
  item and what was added to it, or one line if nothing was.
- Run `mw-mem lesson stale 14`. For each lesson listed, retire it only when
  you can name the evidence that its cause is gone: a fix merged, a version
  moved on, the setting it was written under changed. That is
  `mw-mem lesson set <id> retired <who> "<the evidence>"`, which logs the
  act too. A lesson listed as naming a setting with no source is retired:
  re-add it with `--source` if a settings read still bears it out.
  Otherwise `mw-mem lesson keep <id>`. When unsure, keep. Never delete, and
  do not edit the skill for this.

Eras are not run in the chat: over MCP `factory eras` exits 69 until
tehas's `factory_sessions` carries the agent image, so they stay in a
session that reaches the factory over ssh.

## How the memory learns

`../millwright/references/learning.md`: what makes the data good, how to pick
a lesson's scope, and how to hand over.
