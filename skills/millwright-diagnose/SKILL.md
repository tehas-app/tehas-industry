---
name: millwright-diagnose
description: Use when a millwright pass meets a stopped run whose cause it cannot name from the adapter's known causes, the park names no failing line, the default branch is green in CI but the factory says it is red, or the same stop comes back after a fix. Finds the real cause by reproducing the run's conditions, fixes or files it, and records what it learned. Needs the millwright skill's settings and scripts.
---

# Millwright: diagnose a stop

The millwright pass (`../millwright/SKILL.md`) fixes the stops whose cause is
known: the adapter's `parks.md` lists them. This skill is for the rest. It is
slower and costs more, so a pass calls it only when the cause is not known.

Run every script from `../millwright/scripts/` with `MW_FACTORY=<factory>`,
and keep the pass's hard rules (`../millwright/SKILL.md`).

## The rule

**The failing check is the fact, and where it ran is part of it.** A test that
passes in CI and fails in the factory fails because of a difference between
the two places. Find the difference; do not guess it.

## Steps

1. **Read the newest run only.** `factory park-evidence <issue>` reads the
   newest run's log. Read the park comment's evidence in full, not its first
   line: an intent check often names two or three problems.
2. **Compare with CI.** Is the default branch green on the run's base commit?
   Did other runs on the same base pass the same step? A stop that comes and
   goes on one base points at the run's conditions, not the change.
3. **Reproduce, closest place first.** Stop at the first one that fails:
   1. On your own machine, the failing file alone, then the whole gate.
   2. The same under the conditions an agent's runner may add: `nohup` (a
      signal ignored at the start cannot be trapped), stdin from `/dev/null`,
      `setsid`, an empty environment (`env -i`), and many copies at once for
      load.
   3. On the factory host, in a scratch checkout, with `env -i` and a scratch
      `HOME`. Never in the factory's own environment.
   4. In the factory's sandbox image, with a running run's limits, mounts and
      network. Read those from the running container (`docker inspect`):
      mounts, network and the **names** of its variables, never their values.
      Mount a scratch checkout at the run's path. Give it the run's network:
      `--network none` or a missing cache is your artefact, not the run's.
4. **Read the full output of the failing case.** A gate prints one line a
   failure. Run the file alone, in the place that failed, and read the case.
5. **Check your own artefacts before you trust a result.** False leads seen:
   a scratch tree made world-writable so the container user could write
   (refused by the instance check), no network, no cargo cache, a file run
   without the runner that builds what it needs.
6. **Fix the cause, or file it.**
   - A test or tool of the product, and the owner lets you change code: fix
     it in a worktree, gate it under the conditions that failed, and open a
     pull request that names the cause and how you reproduced it.
   - Anything else: file a finding (below).
   Then change the stopped issues so the next run starts: a one-line note
   that names the fix, and the label again.
7. **Record.** `mw-mem case add` with the real cause and how it was found,
   `mw-mem lesson add` for the method if it is new, `mw-mem lesson seen` (it
   prints the lesson it counted) if it held again.

## Claims in an issue

Before a note says something to a run, check it where the run will see it:

- A branch to continue from must be on GitHub. A fresh start removes a branch
  that lives only in the workspace, and the workspace's `tmp/` with it.
- An expected output must be read in the code, not in an old test's stub.
- A file, function or line named must exist on the default branch at that line.

## File a finding

A finding is anything a person should fix outside the issue at hand: a bug in
the factory, its agent, the industry or a host, a gap in a tool, a security
problem. It goes to the backlog, and only there. `millwright-triage` plans
what becomes of each finding, and the owner approves the plan: a component's
own tracker may be public.

1. `file-issue search <words>`. If it is already filed, add what is new as a
   comment on the backlog issue.
2. Write the body: what happened, the evidence (issue, run, log line), how it
   was reproduced, what it costs, and the fix if known. No tokens or keys (the
   script refuses a body that looks like one).
3. `file-issue new <component> <severity> "<title>" body.md`. Severity:
   `critical` breaks a factory, loses data or is a security problem; `high`
   stops work with no workaround; `medium` costs time and has one; `low` is
   small. A finding of the kind the triage skill calls security gets
   `security` as a fifth word, which adds that label.
4. `mw-mem act <issue> file <url>` with the factory issue that showed it.

Never `industry-millwright open` in a component's repository, and never comment a
finding there. A backlog issue cannot block a factory issue: when a finding
stops the line, say so in the report so a person can move it.
