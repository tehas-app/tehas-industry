---
name: millwright-audit
description: Use when a millwright pass finds nothing to queue and nothing to shape, or when the owner asks, to audit a component of the industry through one lens - security, error handling, type safety, performance, architecture or simplicity - and file what it finds in the private backlog. Also the patrol of a target's dependencies against published advisories (patrol.md), which comes before the audits. The fallback workload of an idle millwright; audits may loop and run side by side, one lens each. Needs the millwright skill's settings and scripts.
---

# Millwright: audit a component, one lens at a time

When the line is full, nothing is left to shape and no stop needs a pass,
the millwright audits a component instead of waiting. An audit reads one
component's code through **one lens** and files what it finds in the
private backlog, where triage decides what becomes of it. One focus keeps an
audit deep: six narrow audits find more than one broad one.

Run every script from `../millwright/scripts/` with `MW_FACTORY=<factory>`,
and keep the pass's hard rules.

## The order

Idle work runs in this order, and each step runs only when the one before
it has nothing to do:

1. **The line.** A stop to unstick, work to queue or an issue to shape comes
   first, always (see "Stop for the line").
2. **A patrol.** When `industry-patrol next` names a target, patrol it
   before any audit: read `patrol.md`. It needs `industry-patrol` on `PATH`
   and `[patrol]` in `industry.toml`; without either there is no patrol, the
   report says which, and the audits go on.
3. **An audit.** Otherwise, or when the patrol has ended, an audit through
   one lens (below).

## The lenses

| Lens | Looks for |
| --- | --- |
| `security` | secrets in code, logs or argv; injection into shell, SQL or prompts; a boundary crossed (container, account, repository); unchecked input from an issue, a model or the network |
| `error-handling` | a failure swallowed, retried without bound or reported as success; a missing timeout; cleanup skipped on an error path; an exit status that lies |
| `type-safety` | `any` and casts that hide a shape; untyped JSON trusted as typed; a nullable read without a check; stringly typed state |
| `performance` | work per call that could be per run; process starts in a loop; unbounded reads, lists or retries; a hot path that blocks |
| `architecture` | a module that knows another's internals; one concern spread over many files, or many in one; a contract held only by convention; a duplicate source of truth |
| `simplicity` | dead code, a branch no input takes, a layer that only forwards, a feature flag that never flips, code a smaller construct would say |

A component that ships its own review lenses (a `code-review-<lens>` skill
or prompt) gives the lens's text: read that first and audit by it. The
adapter says where each target keeps them.

## Which audit next

The targets are the components named in `MW_AUDIT_TARGETS` (words of
`MW_COMPONENTS`), or, without it, every component with a repository.

1. `mw-mem audit list <target>` shows the target's lenses: when each last
   ran, on which commit, what it filed, and what runs now. Bare, it shows
   the 20 rows of any target run most lately, `--all` every row.
2. `mw-mem audit next <target>` names the lens to run: one never run first,
   then the one whose last run is oldest. It skips a lens that runs, and
   exits 1 when all six run.
3. **Search first.** Before the row, `file-issue search <words>` on its
   own, with words for the findings the lens expects on this target (its
   "Looks for" column), and read the result: what is already filed, under
   any lens and by any factory's session. GitHub's search needs every word,
   so search a few short queries rather than one long one. A finding filed there is
   not filed again, whatever lens finds it.
4. `mw-mem audit start <target> <lens> <commit>` records the start and
   prints its id. It exits 1 when that lens already runs on that target:
   never two audits of one lens at once. Audits of other lenses may run
   beside it, each with its own agent.

Audit the newest release tag, or the default branch when the component has
no releases. Audits loop: when every lens has run, the oldest runs again on
the newer code.

## One audit

An audit's agent writes nothing to any forge: no close, reopen, merge,
comment, label, edit or push, and no `gh api` write. That is not left to its
brief. The pass clones the target (the newest release tag, or the default
branch) into a scratch folder of its own, writes the brief to a file, and
starts the agent there with

    audit-agent <clone> <brief-file>

which loads the factory's settings and runs `MW_AUDIT_AGENT`, the harness's
headless command (`pi -p`), in a sandbox that bubblewrap makes, where no
credential of the pass exists:

- its own PID namespace and `/proc`, so no environ of the pass can be read;
- no descriptor of the pass: the script closes every inherited one, the
  binary refuses to start with one left (a descriptor on a folder reaches
  past the mounts), and the agent's output and error are pipes;
- of the pass's environment only `PATH`, `HOME`, the locale and terminal
  variables and those `MW_AUDIT_AGENT_ENV` names, such as
  `ANTHROPIC_API_KEY`: a forge variable, an `MW_` one or a `*_FILE` one
  there is refused;
- only the system's folders (`/usr`, `/etc`, `/opt` and the like),
  read-only. The home is an empty tmpfs at the same path, and `/tmp` is one
  too. `/home`, `/var/lib`, `/run` and `/mnt` are not there, so neither is
  the pass's `gh` hosts.yml, `~/.ssh`, `~/.config`, its state or a host's
  secrets folder;
- the clone, the one place it writes, with its `.git` read-only, so it
  leaves no hook for the pass to run;
- the network, for its model, but no `GH_` or `GITHUB_` variable, an empty
  `gh` configuration, a git configuration that pushes nowhere, no SSH agent,
  and `MW_AUDIT=1`, under which `file-issue new` and `comment` exit 77.

The agent's own install and model login are shown to it only when
`MW_AUDIT_AGENT_KEEP` names them (words, absolute or relative to the home,
such as `.pi/agent/auth.json .local/share/pi`), read-only. A kept path that is
or holds `~/.ssh`, `~/.config`, a secrets folder or a file a key variable
names is refused. The clone must carry no credential: a GitHub token
anywhere in its git configuration, a URL with a password or an http one
with a user (a remote's `url` or `pushurl`, an `insteadOf` section), or an
extra header stops it with 64.

The network stays, for the model, so the agent can reach what listens on
the host's loopback. That holds no credential of the pass, but a local
service that takes writes without a key is in its reach.

It exits 78 and no audit runs without `MW_AUDIT_AGENT`, with a kept path or
passed variable it refuses, with a descriptor left open, with an agent whose program the sandbox does not show, or on a host
where bubblewrap cannot make the sandbox (the message names what to install
or allow): report it, and the owner fixes it. It never runs the agent
without the sandbox. Never audit in the pass's own shell, or through a
subagent that shares it: that agent holds the pass's `gh`. Read only what the
agent printed, and remove the clone after: never run anything in it.

The agent does steps 1 to 3 and prints its checked findings as text. The pass
that started it does step 4 and 5.

1. **Scope.** Read the component's map (README, AGENTS.md or equivalent) and
   pick the parts the lens bears on most. Do not read the whole tree: a lens
   has a few places that matter (the boundaries for `security`, the long
   runs and their kill paths for `error-handling`, the hot loops for
   `performance`).
2. **Read through the lens only.** Note a finding outside it in one line
   for the lens that owns it; do not chase it.
3. **Check every finding** against the code at the commit read: the file
   and line, the input that reaches it, what happens. Run it when the claim
   is about behaviour. A finding that cannot be shown is dropped, not filed
   as a maybe.
4. **Search, then file (the pass, not the agent).** Read the findings the
   agent printed. `file-issue search <words>` on its own again for
   each finding, read the result against what step 3 of "Which audit next"
   found, then `file-issue new <component> <severity> <title> <body-file>`
   for each finding not filed yet, one finding each. The body says the lens,
   the commit, the file and line, how it was shown, and what would fix it.
   A security finding follows the triage skill's rule: it stays private and
   its verdict is the owner's. File one of the kind that rule names
   ("Security findings stay private") with `security` as the last word, so
   it carries the label from the start.
5. **End it.** `mw-mem audit end <id> done "<backlog#n ...>"`, naming what
   was filed, or nothing. An audit cut short is `abandoned`, so its lens is
   picked again.

## Stop for the line

An audit or a patrol is the idle work. When a pass has a stop to unstick or
work to queue, that comes first: end or pause the audit or patrol
(`abandoned` when it will not resume) and do the pass.

## Report

One line per audit: the target, the lens, the commit, and the backlog items
it filed, or "nothing found". A patrol reports as `patrol.md` says. Findings are triaged with the rest of the
backlog (`../millwright-triage/SKILL.md`).
