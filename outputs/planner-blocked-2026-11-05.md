# Issues blocked by the planner's section rule (2026-11-05)

## Root cause

`tehas`'s planner reads **`## Deliverables`** and **`## Acceptance criteria`**
sections and nothing else. A body whose criteria sit under **`## Done when`** is
`draft-invalid`: the turn produces nothing and the issue sits under
`tehas:question` with no visible way out. This is `planning.md:25-29` on main,
which I authored in `4005c91` and had merged before I read it. I checked
`wc -c` on a stale local checkout and reported the doctrine as missing. It was
not missing, and the conclusion cost me the evening.

## Two failures that look identical and are not

| the comment says | what happened | the fix |
| --- | --- | --- |
| `did not finish: it exited with status 2` | nothing drafted; the body gave the planner nothing to ground | rename the heading, or add the paths the planner cannot find, then end the session and re-apply `tehas:plan` |
| `Drafted plan: ... It has N open points` | a real plan exists in the comment, parked on unanswered decisions | **read the plan off the comment**, write the answers into the body, re-apply. Re-writing the body from scratch discards the work that turn already did |
| `does not make the drafted plan this issue's text` | expected. The body is the brief; the plan is stored separately | do not edit the body expecting it to become the plan; end the session and tick **File this plan** |

## The 19 issues under `tehas:question`, and which fix each needs

`session` is the newest plan-turn comment. `drafts` counts comments starting
`Drafted plan`, which is the difference between parked and never-drafted.

| Issue | drafts | Fix |
| --- | --- | --- |
| #367 | 2 | two drafts parked on open points; body answered 2026-11-05, needs the session ended and re-applied |
| #353 | 1 | criteria under `## Done when`: **rename the heading** first, then re-apply |
| #308 | 1 | same: **rename the heading**, then re-apply |
| #283 | 0 | criteria under `## Done when`: **rename the heading**. Never drafted |
| #397 | 0 | turn exited 2. Anchored to `crates/foreman/src/github.rs`; session predates every edit |
| #436, #368 | 1 | drafted and parked; end and re-apply |
| #462 | 1 | exited 2 once, then drafted. Body fixed after the session started |
| #463, #464, #465 | 0 | exited 2. Titles and `"problem"` fields were destroyed by the plan run and are restored; end and re-apply |
| #466 | 1 | drafted; the no-merge gate in the brief was unsatisfiable and is fixed |
| #449 | 0 | re-apply; the notice channel is still the owner's call |
| #403 | 0 | premise unsound: `tehas-industry-fleet` is not a repository. Correct the body before planning |
| #410, #327 | 0 | share a fence violation; likely #409's merge guard, not a body problem |
| #326, #303 | 0 | re-apply |
| #402, #413, #414 | 0 | already split into filed children: label `tehas:ready` or close. Planning a parent re-duplicates its children |

## Outcome of the pass (same evening)

Nine issues moved to `tehas:ready` and none needed the planner: **#353, #308, #283**
(heading renamed from `Done when`), **#462** (its `## Acceptance criteria` list was
rebuilt from its own spec block, which is what `## Spec (pi-spec v1)` had been
carrying while the heading the planner reads was absent), **#463, #464, #465, #466**
(criteria and paths already present, and #462's siblings), and **#397** (body
complete and verified against `crates/foreman/src/github.rs:84` and :708, parked
since 2026-11-04 for want of this read).

The rule that made this possible is `planning.md:33-35`: a body that already has
Deliverables with paths and Acceptance criteria is a cycle's issue as it is, and
the planner calls it a duplicate of itself. Eleven issues were sitting on
`tehas:question` because someone reached for `tehas:plan` on a body that did not
need planning. **Ask whether the body needs a plan before applying the label.**

Still behind `tehas:question` and genuinely needing either the planner or an
owner decision: **#449** (notice channel), **#436, #368, #327, #326, #303, #410**
(no criteria section at all), **#403** (premise unsound, `tehas-industry-fleet` is
not a repository), **#402, #413, #414** (already split; label ready or close, do not
plan a parent), **#367** (two drafts parked on open points; read them off the
comments), and **#113, #111, #58, #41, #38, #35** (long-standing).

## Notes for next time

1. **Name the section the tool reads, not the section that reads well.** `Done
   when` is friendlier prose and invisible to the planner. A body written for a
   planning issue gets `## Acceptance criteria`; `## Done when` is for issues
   already labelled `tehas:ready`.
2. **A body edit reaches no open session.** `planning.md:27-29`. Every body repair
   in this pass is invisible until the session ends and `tehas:plan` is re-applied.
   Say so whenever a body is rewritten, or the fix never lands.
3. **Read `"problem"` and the criteria count, never the title.** Four plan runs
   today landed `"problem": "feat: feat"`, and #462 lost its entire spec block.
   Both look normal in a list, because `feat:` is what a feature title starts with.
4. **Verify doctrine with `git show origin/main:path`.** Not the working tree, and
   not a byte count.
5. **A negative gate must be satisfiable.** #466's banned the bare word `merge` in
   source text, which forbids the crate from documenting its own rule. Unsatisfiable
   safety gates get deleted, which is worse than never writing one. Needles go on
   recorded argv; only multi-word sequences go on source text.
6. **Never name the private end-to-end repository in a public body.** #462 and #466
   named it inside the very criteria that forbid naming it. Zeroed.
7. **A heading the planner reads is load-bearing, and so is keeping it.** #462 lost
   its `## Acceptance criteria` heading when a resolutions section was spliced into
   the body; the criteria survived inside the spec block, so nothing looked broken
   and the issue was unplannable. After any body rewrite, re-check the headings
   `## Deliverables` and `## Acceptance criteria` are present as headings, not just
   present as content.
