# tehas: telling the causes of a stop apart

Read with `parks.md` when a run stops. Used by the pass and by `millwright-diagnose`.

## Telling causes apart

`factory park-evidence <n>` shows the cap, the park comment, the gate's
`FAILED:` lines and the branch's diff. In order:

0. The disk. Under the floor, or `No space left on device` in the run's log, or
   several unrelated issues parking on one host within hours: the stop is the
   environment, whatever the handoff says. Work through `millwright-disk`, then
   requeue with a one-line note. A complete, committed change may need only
   that (three unrelated issues on one host in a day, one after two slots).
1. The default branch's CI on the cycle's base. Red: the park is true; hold
   unstarted work until it is green, then requeue with a one-line note.
2. The `FAILED:` lines. A failing test the issue does not touch is a flake or
   the environment, not the change.
3. Green CI and "baseline red": suspect the host (its environment leaking
   into tests, load). Every such case so far was. Compare with cycles that
   passed base health on the same base. When the park names no failing
   line, run the gate on the base in a scratch checkout on the host (below)
   and read its `FAILED:` lines; then run the failing file alone a few
   times. A file that fails only inside the full gate is a load-sensitive
   test: file it, and do not requeue until it is fixed.
   The same files red in several cycles on a CI-green base is the sandbox,
   not the host: a test that reads the host (the slice, cgroups) or that the
   container's guards change (pi-rukas's public-hygiene guard blocks
   `gh api graphql` even in stubs). On 2026-10-27 `dispatch_poll_test.sh` and
   `dispatch_shadow_test.sh` parked #848 and #818 that way (backlog#6, #7).
   Requeueing parks again, so leave the line idle rather than refill it, and
   say so in the report. The finished change is in the kept workspace:
   `git diff main...<branch>` in `~/tehas/work/<repo>-<n>`, apply it on main,
   run its own tests, and open the pull request by hand.
4. The branch's diff against the deliverables' paths: a file outside them is
   a fence breach; name it or forbid it.
5. The workspace's `git status`: a dirty checkout parks the next step.
6. `push-refused:commit-pr` (non-fast-forward): the cycle's first push may
   have landed before it rewrote its commit. `git ls-remote` the branch; if it
   holds the work, read it and open the pull request from it (#793).
7. `forks_refused` above 0 on the cycle's end line and runner exit 30, often
   at the commit step: the container hit its process limit (the baseline gate
   and the developer at once). The issue is not at fault. A role with zero
   turns means a review lane did not run: read which lanes ran before calling
   the change reviewed. What the pass does next depends on the grant:
   - `MW_GRANT=owner`: requeue with a one-line note, once no draft of the
     cycle is open.
   - `MW_GRANT=millwright`: the grant cannot requeue after a park, and another
     account may have started the run. Do not comment or label. The retry is
     the person's tick, `Retry from a clean start`, and only once no draft of
     the cycle is open (`parks.md`, "Stuck pull requests"). The one-line note
     goes in the hand-off to them (README, "Grant mode").
8. `child-timeout:adversarial` with cause `self-killed:child-bound`: the
   adversarial reviewer hit its own bound, `PI_ENSEMBLE_ADVERSARIAL_BOUND_MS`.
   pi-rukas reads it per call: 30 minutes by default, a value it cannot read
   falls back to that, and one above 4 hours is clamped to 4 hours. No factory
   sets it. The park's `override:` line names `PI_ENSEMBLE_DEVELOP_BOUND_MS`,
   `PI_ENSEMBLE_EXPLORE_BOUND_MS` and `PI_ENSEMBLE_LENS_BOUND_MS`, and
   `PI_ENSEMBLE_REVIEW_WALL_CLOCK_MS` is the review's wall clock: none of them
   moves this bound. It is the owner's setting, a line in the factory's
   `instance.env`, which tehas passes to the container as it is. Past 2 hours
   the cycle's spawn backstop, tehas's `TEHAS_CHILD_TIMEOUT`, ends the child
   first, so a larger bound needs that raised too. The pass names the setting
   in its report and changes neither (`parks.md`, section 1).

Never run the gate on the host in the factory's environment. If it must run
there, use `env -i HOME=<scratch> PATH=/usr/bin:/bin bash scripts/verify.sh`
in a scratch checkout.
