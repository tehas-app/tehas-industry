# What a tehas factory leaves

Read with `../SKILL.md`. Paths are under the factory user's home. The cleaner
is `tehasbot clean`, on `tehas-clean.timer` every hour; `factory clean` runs it
now. Its steps and their guards are in the tehas manual, `host/docs/tools.md`,
"tehasbot clean".

The cleaner takes things after `TEHAS_CLEAN_AFTER` hours (24). Under
`TEHAS_CLEAN_MIN_FREE` free (30g) it takes build output and Docker's build
cache whatever their age, so on a host that is short it is already cleaning
hard, and a run of `factory clean` adds only the time since the last hour.
Under `TEHAS_CYCLE_MIN_FREE` (10g) no cycle starts: the dispatcher's `holding:`
line in `factory decisions` says so, and that is why a starved factory goes
quiet instead of failing.

A cycle's build can use more than the hold leaves. A host at 11 GiB free starts
a cycle that a Rust build then fills.

## Build output of ended cycles

- **Where:** `tehas/work/<name>-<issue>`, its `.before-retry` beside it, and the
  worktrees of either, under `.worktrees/`, whichever of `TEHAS_CLEAN_DIRS` a
  build left. `<name>-<issue>.state/cache` too.
- **Made by:** every cycle that ended and kept its workspace: a park, an abort,
  a kill. A cycle that merged or left a pull request removes its workspace.
- **Size:** 3 to 7 GiB per Rust workspace. This is the usual top of the list.
- **Taken by:** the cleaner, step 1. The workspace itself goes in the
  dispatcher's sweep, after 7 idle days.
- **Do:** `factory clean`. It keeps the sources, `.git`, uncommitted work and
  the agents' notes, so the factory's finish still has what it needs.
- **Check first:** nothing: the cleaner holds the issue's lock. When it keeps
  one anyway, its line says why:
  - `its lock is held`: a cycle is running, which is right.
  - `no lock to hold`: there is no lock file, so nothing is removed. A cycle
    that was killed can leave this. File it when it stays.
  - `git could not name the gitdir of one of its worktrees`: a stale worktree
    record. File it when it stays.

## A manual session's build

- **Where:** `tehas/dev/<name>.state/target`.
- **Made by:** `tehas dev` sessions. The clone lives on after the session ends.
- **Size:** 6 GiB seen on one host.
- **Taken by:** nothing. The cleaner never enters `tehas/dev`, and neither
  `tehasbot clean --dry-run` nor `tehas status` reports it. Only
  `factory disk --full` shows it.
- **Do:** ask a person, with `rm -rf ~/tehas/dev/<name>.state/target`. The
  manual gives that command.
- **Check first:** no session is open in `<name>`.

## Agent runs

- **Where:** `.pi/agent/ensemble-runs/issue-<issue>` and `plan-<issue>`,
  `tehas/live/console-<issue>.txt`.
- **Made by:** every cycle and plan.
- **Size:** about 7 MiB each; 1 GiB over 150 runs.
- **Taken by:** the dispatcher's sweep, with the issue's workspace, orphans
  included. Nothing to do unless it stops shrinking.
- **Do:** wait. File it when it grows past a few GiB.
- **Check first:** nothing: no person needs to remove it.

## Docker

- **Where:** `docker system df` in `factory disk --full`.
- **Made by:** sandbox builds (build cache, dated `tehas/pi-rukas` tags, `sha-`
  bases). `stopped` lines are containers an aborted cycle left.
- **Size:** tens of GiB; 41 GiB of build cache and 77 GiB of images once filled
  a host.
- **Taken by:** the cleaner, steps 2, 4 and 5, except what a container or a kept
  tag holds. A `release-` tag is the rollback and stays until the release
  pruning takes it. Volumes are never touched.
- **Do:** `factory clean`. A stopped container that stays past a day: ask a
  person, and file it.
- **Check first:** for a container, that its issue has no running cycle. Volumes
  are a person's call.
