# The merge queue

Date: 2026-11-05. Status: draft for the owner. Nothing here is built.

The millwright merges a factory's approved pull requests in batches: several
PRs on one branch, one CI run, one merge into main. It comes from the backlog
run on tehas-app/tehas on 2026-11-05, which merged about 45 approved PRs this
way by hand-built workflows. The notes of that run are linked under
"Learnings".

## Why

Merged one at a time, the PRs of that run cost:

- CI: 93 `verify` runs in 14 hours, up to four per branch, because main kept
  moving and each branch took main in and ran again.
- Merges: one merge call per PR, and each one is a place where the merge can
  be denied or fail.
- Conflicts: every merge into main made the PRs behind it conflict, mostly on
  CHANGELOG.md.

A batch puts several approved PRs on one branch, runs CI once, and merges
once. GitHub marks each carried PR as merged, because its head commit is now
in main, and each PR's `Fixes #N` closes its issue.

## What the owner asked for

- Merge approved PRs in batches, Features and Fixes apart.
- Batches on several lanes at once, with a setting for how many.
- Each queue starts on its own schedule or by hand, per factory.
- One section on the factory page that shows the queue, in plain queue words.
- A role that unblocks conflicted PRs, by priority, with Features first.
- An epic closes only when all its parts are done and merged.
- Any ticket can still be resolved by hand, and then drops out.

## Two queues

There are two queues, named the same everywhere: the settings, the factory
page, the chat and the notes.

| | Features | Fixes |
| --- | --- | --- |
| Carries | PRs whose issue is a part of an epic | every standalone PR: bugs, chores, single-ticket features |
| Batch PR title | `Epic Express 🚂-<pr>-<pr>-...💨` | `Choo-Choore 🚂-<pr>-<pr>-...💨` |
| Picks | a batch that finishes an epic first | the lowest numbers first |
| After a merge | closes the epics it finished | nothing more; the next patch release picks it up |

- The rule is mechanical: a PR whose issue is a part of an epic goes to
  Features, every other PR to Fixes.
- The two never mix in one batch.
- Batch PR titles keep the fun names. The PR numbers are joined by `-`, with
  no batch number and no `#`, for example
  `Epic Express 🚂-1484-1487-1491-1494💨`. Everywhere else (the factory page,
  the settings) the words are plain: merge queue, batch, lane, queued,
  started.
- Fixes have no milestone. They are a bunch of fixes that end up in the next
  patch release when one is cut.

## Lanes, batch size and picking

- A factory has `lanes` lanes, each running one batch at a time: pick, build,
  one CI run, merge. The two queues share the lanes.
- A batch carries at most `size` PRs.
- A free lane serves the first queue in `priority` that has a batch ready. By
  default that is Features, then Fixes.
- A PR rides one lane at a time. A lane claims each PR it takes, and skips PRs
  another lane or the track-worker holds.
- **Features picking.** An epic is finishable when every part still open has
  an approved PR and they fit in one batch. The lane takes the finishable epic
  with the lowest PR number, puts all its parts in in their order, and fills
  any seats left from the lowest number up, preferring parts of epics that
  are nearly done. An epic with more parts than `size` goes out over several
  batches.
- **Fixes picking.** The lowest PR numbers first.
- A lane waits a few minutes for a batch to fill to `min_size` before it
  builds a batch of one, which costs a full CI run for no gain.

### Stacked parts

- A part may ride a batch when each part it builds on is closed, already
  merged, already done on main, or rides the same batch ahead of it. The batch
  branch merges the PRs in that order, so a part is built and checked on top
  of its base.
- A part that builds on another is branched from that part's branch, not from
  main, and kept up to date with it. Two parts made from main that edit the
  same lines conflict with each other in the batch.
- A part never rides while another lane holds a part it builds on.

## Building a batch

1. A branch `batch/<queue>-<first>-<last>` from main. An existing branch of
   that name is replaced.
2. `git merge --no-ff <head sha>` for each PR in order. A conflict on
   CHANGELOG.md only is resolved in the batch branch (keep both entries under
   Unreleased). Any other conflict aborts that merge, and the PR goes to the
   track-worker.
3. After the first PR is in, open the batch PR to main as a **draft**, titled
   for all planned PRs. Its body starts with a status line and a checklist,
   one line per PR: `- [ ] #N title`. Keep it current: tick a PR that merges
   in, strike one that is left out (`- ~~#N~~ conflicts with main, left out`),
   retitle to the PRs actually carried, and move the status through
   building, CI running, CI rerun, green, merged. On a rebuild, the checklist
   is written again from the PRs in the batch; the branch's merge commits are
   the truth, never the body.
4. A quick local check only. The full gate is CI's job.
5. **Green:** the batch PR comes out of draft (`gh pr ready`) right away. A
   draft always means "still building or testing"; a ready batch PR means
   "green, safe to merge".

## Merging

- The millwright merges as its GitHub App, `tehas-app-millwright`. tehas
  never merges. The owner's approval is the queue's `mode` setting, not a
  click per merge.
- The merge is continuous: on green, not on a timer. In the run, green
  batches waited up to 30 minutes for a pass, and five piled up at once.
- One merger per repository. Merges are serialized: Features first, then by
  number. Before each merge, check the batch again: its carried PRs (see
  "A ticket resolved by hand drops out") and its mergeable state.
- After each merge into main, the next green batch may turn CONFLICTING. It
  takes main in at once (CHANGELOG.md mechanically), pushes, runs CI again,
  and merges. Budget one more CI round per batch merged ahead of it.
- A carried PR is recorded as merged when its head commit is an ancestor of
  main, without waiting for GitHub's state, which can take minutes.
- Each carried PR gets a comment "Merged in <batch title> #N", so every ticket
  points at its batch.
- A merge that is denied or fails leaves the PRs in the queue. They are never
  marked done.

## When an epic closes

An epic closes once all its parts are done and merged:

- every part is closed as completed, and
- each part's PR is merged into main, or the part needed no change and was
  closed as already done on main, with the evidence in a comment.

A part closed as not planned, or closed while its PR is still open, keeps the
epic open.

The check runs after **every** merge into main, whoever merged it, and as a
sweep of every open epic on each pass, not only the epics a batch touched. In
the run, epics whose last part merged in an earlier run's batch, or outside
any batch, sat open with every part done. The comment that closes an epic
lists the parts, their PRs and the batches that carried them.

On the factory page, a Features batch shows "Finishes #E" only when its PRs
are all the epic's remaining parts.

## A ticket resolved by hand drops out

Any ticket can be resolved by hand, outside the queue: its PR merged or closed
by a person, or its issue closed. It then drops out.

- **Queued:** the pick skips a PR that is no longer open or whose issue is
  closed, records why ("resolved by hand: merged", "closed", "issue closed"),
  and releases any claim.
- **On a batch, while assembling or in motion** (built, CI running, or green
  and waiting): the batch checks its carried PRs while it waits for CI and
  again before it merges.
  - *Merged by hand:* tick it as "merged by hand" and go on. If it was
    squashed or rebased, main now has the same change under other commits:
    take main into the batch branch, resolve to main's version, push, and run
    CI again.
  - *Closed without merging, or its issue closed:* it must not reach main.
    **Rebuild** the batch without it, from main, and run CI again. This is a
    rebuild, not a split. The checklist says `- ~~#N~~ resolved by hand,
    dropped`, and the status line says what happened.
- **The track-worker** skips a PR that is no longer open or whose issue is
  closed, and releases its claim.

## The three kinds of red

A red batch is classified before anything is done about it.

1. **Runner fault.** Missing toolchain, disk full, a hang or a cancel at the
   time limit, no runner. Not the batch's code: rerun, on another runner if
   one is there, and never split. Check the runner pool's health before a
   batch starts. In the run, one of two online runners had no cargo and a full
   disk, and its failures were first read as code failures.
2. **Flaky test.** Only tests on the known-flaky list fail. Rerun once, and
   file each flaky test so the list shrinks. The list comes from the history
   of reds that passed on rerun, by test name across batches. Two flaky tests
   from the same module are usually one fix (in the run: lock tests that wait
   on time, not on state), and that fix goes ahead of the batches it breaks.
3. **Real failure.** First look for an interaction: two PRs green alone, red
   together (in the run, one PR gave a function a second argument and another
   added a test calling it with one). Fix it in the batch branch, or in the
   later PR, and note it on both PRs. Only when one PR fails on its own is the
   batch split in halves to find it; that PR gets a comment with the failing
   test and leaves the batch.

A batch whose carried PR conflicts in code is dissolved at once, and the PR
goes to the track-worker.

## The track-worker

A role of its own, separate from the two that unblock PRs today:

| Role | Who | What it does |
| --- | --- | --- |
| refresh | industry asks, tehas runs it | merges the base into a conflicting cycle PR, in its own lane |
| conflict takeover | the millwright | takes a conflicting PR the refresh declined and nobody touched for `MW_STALE_HOURS` |
| **track-worker** | the merge queue | keeps the lanes clear: every conflicted approved PR, by priority |

- It scans the approved queue for CONFLICTING PRs that no lane holds, and
  works until none are left, `track_workers` at a time.
- Priority, `track_priority`: Features PRs before Fixes PRs; within each, a
  PR that blocks an epic (all that keeps a Features batch from finishing an
  epic, or a PR another approved PR builds on), then a PR whose fix fills a
  batch, then the oldest.
- It merges main into the PR's own branch (never a rebase, since the ruleset
  denies force pushes), keeps both sides of an additive conflict (CHANGELOG
  entries, table rows, a second arm in a test stub), runs the touched tests,
  pushes, and waits for verify. A conflict that changes meaning gets a reading
  of both sides and a note in the PR saying what was decided. It never merges
  into main.
- It claims a PR while it works on it, so a lane and the track-worker never
  touch the same branch.
- One track-worker service per repository; a restart stops the old one first.
- `rerere` is on in the queue's clones, and its cache is kept: the same
  conflicts come back every time main moves.

## Changelog fragments

13 of the run's ~20 conflicts were in CHANGELOG.md only. The fix at the source
is one changelog fragment per PR, collected into CHANGELOG.md at release
time: tehas-app/tehas#1606. Until a product repo has it, the batch build and
the track-worker resolve CHANGELOG.md conflicts mechanically.

## Settings

Defaults in `industry.toml`, and a factory's own `[merge_queue]` in its
`factory.toml`, which overrides them. Unset, a factory has no merge queue.

```toml
[merge_queue]
lanes = 2                          # batches at once, across both queues
size = 6                           # PRs per batch at most
priority = ["features", "fixes"]   # which queue a free lane serves first
track_workers = 3                  # conflicted PRs unblocked at once
track_priority = ["features", "epic-blocking", "batch-filling", "oldest"]

[merge_queue.features]
mode = "automatic"                 # or "manual"
starts = "when-finishable"         # automatic: when a batch can finish an epic
also_every = "4h"                  # automatic: or after 4 h, with the parts ready
min_size = 1

[merge_queue.fixes]
mode = "manual"                    # or "automatic"
starts = ["09:00", "15:00"]        # automatic: fixed start times, local time
min_size = 2                       # automatic: skip a start with fewer PRs
full_starts_early = true           # automatic: a full batch starts at once
patch_release = "ask"              # after a Fixes batch merges: "ask", "auto" or "off"
```

- `mode = "automatic"` starts a batch on the queue's schedule. A lane waits
  for the next start of that queue, and meanwhile may build the other.
- `mode = "manual"` builds nothing until the owner presses "Start now" (or
  asks in the chat). The queued batch is still shown.
- `priority = ["fixes", "features"]` turns the order round, for example
  before a patch release.
- `patch_release` says whether a merged Fixes batch starts the next patch tag,
  asks the owner, or does nothing.
- The values above are examples. The owner picks each queue's mode per
  factory.

## The factory page

The merge queue is **one section** of each factory's own page (the factory
floor and the plain dashboard), not a page of the industry dashboard. It
follows the pattern of the factory page's optional sections (the host panel,
energy): it reads one published file and is hidden when the file is not
there.

- The industry writes `live/merge-queue.json` into the factory, atomically
  (write beside, rename into place), on each pass and whenever a batch
  changes. A factory with no industry, or with no merge queue, has no file and
  no section.
- tehas renders it with one module for both pages, and knows only the file's
  shape (a JSON schema beside the other `live/` schemas), not how batches are
  made.
- The section shows the two queues side by side, **Features** and **Fixes**.
  Each lists the batch running now, with its lane, and the batches queued
  behind it. Queued batches are the ones the next pick would build, so the
  owner sees what is coming.
- Each batch shows its PRs (each with its issue and state: waiting, included,
  conflicts, failed CI), its status (queued, building, CI running, ready to
  merge, merged), its next scheduled start, its batch PR link, and "Finishes
  #E" when it finishes an epic.
- It shows what the track-worker is on, and why.
- No train metaphor in the admin: merge queue, batch, lane, queued, started.
- Two buttons, which call the industry's endpoint, since the factory does not
  merge:
  - **Start now** on a queued batch, in both modes. A manual start skips
    `min_size` but keeps `size` and every other rule.
  - **Hold** keeps one queued batch back.
- The chat can do the same ("start the next fixes batch").

## Robust GitHub writes

The run met GitHub's own faults on most merges and pushes. The industry's
GitHub client handles them on every write, in code, not in a prompt:

- Retry a merge or a push on a 5xx, a timeout or a transient rule rejection,
  with backoff.
- After every push, check that the PR's `headRefOid` is the commit just
  pushed and that a verify run started. If not, push again (an empty commit is
  fine on a batch branch).
- After main moves, `mergeable` reads `UNKNOWN` for a while. Poll until it
  reads MERGEABLE or CONFLICTING (10 s steps, about a minute) before deciding.
- A CI time budget that knows the runner pool's load.

## Queue states

A ticket's place in the queue is a real state, not done or not done:

queued, claimed, fixing, waiting for CI, flaky red (rerun), blocked (needs a
person), merged, dropped by hand.

- Only "merged" and "dropped by hand" leave the queue. A step that runs out of
  time, or returns while CI is pending, leaves the ticket where it was. In the
  run, "finished" was written for PRs whose CI was pending or flaky red, and
  they fell out of the queue for an hour.
- "Nothing left" is a count of open work (anything approved, building or
  queued), not a flag one worker sets.
- The records live in the industry's state store, never in a working tree a
  person can switch.
- An approval is recorded where everyone can see it: a GitHub review or a
  check run from the millwright's App, not only in the queue's records.

## Non-goals

- Merging by tehas. The factory never merges.
- Reviewing PRs. The queue takes PRs that are already approved.
- Stacking code before review (tehas-app/tehas#396). The queue batches
  approved PRs only.
- Any change to tehas's refresh, or to the millwright's conflict takeover.

## Learnings

The full log of the run, with the times and PR numbers, is at
https://github.com/tehas-app/tehas-settings/blob/main/backlog-run/merge-trains.md.
In short:

- Classify a red run before acting on it; most early reds were the runner.
- Merge latency, not building, sets the throughput: merge on green, as the
  App.
- Every merge into main sets the next batch back by one CI round, almost
  always through CHANGELOG.md.
- The queue's steps must not depend on what a person last typed in a chat.
  Their authority is the queue's settings, and the run's log is state only,
  never permission.
- Close epics on every merge, not inside the batch that happened to carry the
  last part.

## Learnings after the spec (2026-11-05 evening to 2026-11-06)

The run went on overnight, merging about 30 more PRs and closing epic
tehas-app/tehas#1596. What it added to the rules above:

- **The track-worker fits a PR to current main, not only resolves git
  conflicts.** A PR can be green alone and red on top of main with no git
  conflict (tehas-app/tehas#1617: a new workspace crate that a test helper's
  fixed list of members left out). Such a PR goes to the track-worker with the
  failing test. It decides by the kind of block, and a repair is done when
  verify is green on current main, not when git says "mergeable".
- **The track-worker is a service that sleeps when idle, never a run that
  ends.** It stopped once with an empty queue, and new conflicts then waited
  an hour.
- **When lanes idle and PRs wait on repairs, repairs get the capacity.** At
  the tail of a backlog the slowest repair, not the number of lanes, sets the
  pace.
- **A PR held for review is still kept up to date.** "Held" stops the merge,
  not the upkeep (tehas-app/tehas#1612 went stale in a night).
- **A value each PR recomputes is recomputed after the merge.**
  `scripts/bash-lines.max` became a second CHANGELOG.md: every part of an
  epic that lowers the bash count conflicted there.
- **A lane waits for `min_size` up to a timeout; a batch of one is the PR
  itself.** Overnight, with tickets arriving one at a time, batches averaged
  1.6 PRs, and a one-PR batch PR only added a step. A tree that verify has
  already passed is not run again.
- **Scale to the runner pool.** For hours one runner carried all CI; with few
  runners, fewer lanes and larger batches.
- **One merger, which records its own merges first.** A lane's merge step and
  the continuous merger raced once, and the lane took the other's merge for a
  hand merge.
- **Approvals, claims and outcomes are records in the state store.** A
  review's approval once never reached the queue (a file a step failed to
  write), "finished" was used for states that were not finished three times,
  and a general safety check flagged the queue's own claim releases as
  destructive. Queue states are data with names (queued, claimed, fixing,
  waiting-for-CI, flaky-red, blocked, held, merged, dropped); only merged and
  dropped leave the queue, and "the pool is done" is a count of open work.
- **A ticket that ships in pieces lists its pieces.** Three rounds re-handed
  an already merged piece of tehas-app/tehas#1592 until the next piece was
  named.
- **An epic's parts say what each needs**, and the queue reads that column:
  epic tehas-app/tehas#1596 went from filing to closed in about seven hours
  because the free parts ran at once and each owner decision freed the next.
- **Retry forge faults into minutes.** A push was refused with "fatal error in
  commit_refs_rules" for three minutes while the forge's status page said all
  was well.
- **Flaky tests come as a family.** Three tests in one module that wait on a
  clock or a lock failed by turns; fix the module's clock and lock helpers,
  not one test at a time.
- **An empty queue's last job** is one list of what only a person can answer,
  with what each blocks.

The full log and a numbered production checklist are in
https://github.com/tehas-app/tehas-settings/blob/main/backlog-run/merge-trains.md
(the checklist is on its notes branch until the owner merges it).

## Decided by the owner (2026-11-05)

- **A CHANGELOG.md-only conflict skips the fresh CI run.** When the only
  conflict after a merge into main is CHANGELOG.md, the queue resolves it in
  the batch branch (every entry under Unreleased kept once), checks that the
  merge with main is otherwise clean, and merges without running CI again.
  Moot once a repo has changelog fragments (tehas-app/tehas#1606).
- **A release waits for an epic still in later batches.** While some parts of
  an epic are merged and others are queued or in a batch, a release tag of
  that product waits until the epic's last part is merged, so a release never
  ships half an epic.

- **The industry builds its own batches; GitHub's native merge queue is not
  used.** The industry may move off GitHub, so the merge queue must not live
  in GitHub. Everything the queue does with the forge (open and retitle a
  batch pull request, mark it draft or ready, read a check's result, merge,
  read whether a PR is mergeable, and a PR's issue links) goes through the
  forge interface (tehas-app/tehas#800 is the factory side of the same idea),
  so a second forge needs only an adapter. GitHub-only words in this spec
  (draft, `gh pr merge`, verify) name what the GitHub adapter does.

- **A merge hold for a release: the release sets it, a person can too, and
  both end on their own.**
  - *By default the release sets it.* The release tooling (`tag-release.sh`,
    or the millwright when it cuts a release) holds the product's merges from
    the moment the release pull request is opened until the tag is pushed,
    then releases the hold. Building and CI go on during a hold; only merging
    waits.
  - *A person can set one:* "Hold" in the factory page's merge queue section,
    or a request in the chat, for anything else (an incident, a risky deploy,
    a release cut by hand). "Release" ends it.
  - *Every hold has a time limit* (`hold_max`, default 1 hour, a setting), so
    a forgotten or crashed hold cannot stop the queue. The merge queue section
    shows who set the hold, why, and when it ends.
  - *Where a release can tag a fixed commit*, the hold only needs to cover the
    release pull request's own merge.

## Open questions

None left at the time of writing.
