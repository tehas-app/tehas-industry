# tehas: audits

Read with `../../../millwright-audit/SKILL.md`.

## Targets

Set `MW_AUDIT_TARGETS` in the factory's `millwright.env` to the components
worth auditing, as words of `MW_COMPONENTS` (`"pi-rukas tehas"`). Audit the
newest release tag: tehas's `vX.Y.Z`, and for pi-rukas the tag that
`PI_RUKAS_FOLLOW` in the host's `host/versions.env` leads to. The last
`PI_RUKAS_FOLLOW` line counts. A host installed from a release (v1.1.0 on)
pins a commit, `commit:<sha>`: audit the newest pi-rukas tag at or after
that commit. A host on a checkout follows a line, `release:<line>`: audit
the newest tag of that line.

## Patrol targets

A patrol (`../../../millwright-audit/patrol.md`) scans the repositories in
`[patrol] targets` of `industry.toml`, by `owner/name`; `industry-patrol`
refuses any other. The trial's targets, and the lockfiles each has today:

| Target | Visibility | Lockfiles |
| --- | --- | --- |
| tehas-industry | private | `Cargo.lock` |
| tehas-yokoten | private | `Cargo.lock` |
| tehas | public | `console/Cargo.lock`, the npm lockfiles under `host/` |
| pi-rukas | public | `bun.lock` |
| tehas-polyfill | public | `bun.lock` |

The scan finds the lockfiles in the clone itself and reports each it cannot
read as not covered. A factory's own product is not a target until its
`factory.toml` says `[patrol] product = true`, which waits for the trial's
record and the owner's approval. Each target needs a word in
`MW_COMPONENTS` for its findings to be filed under.

## Lens texts

pi-rukas ships its six review lenses as skills: `skill/code-review-<lens>/SKILL.md`
(`security`, `error-handling`, `type-safety`, `performance`,
`architecture`, `simplicity`). An audit of any target reads the lens's text
from there first: they are the same lenses the factory's own reviews use.

## Where findings go

Search before the row: `file-issue search <words>` reads the backlog and
both trackers, so run it before `mw-mem audit start`. A finding another lens
or another factory's session filed is not filed again.

`file-issue new pi-rukas ...` or `file-issue new tehas ...`, like any
finding. Every finding is filed in the backlog first, whatever its
component. Both trackers are public (checked 2026-10-28): a security
finding about either stays in the backlog, and its fix is the owner's to
route (`triage.md`). A private target's approved fix may go to its own
tracker at triage. The list is not what decides: `file-issue visibility
<component>` is, and a repository it cannot read counts as public.

Read-only: an audit reads a clone of its own, never the host's checkout or
a cycle's workspace, and runs nothing on the factory host. Its agent writes
nothing to any forge, and is started so that it cannot:
`scripts/audit-agent <clone> <brief-file>`, with
`MW_AUDIT_AGENT` set in the factory's `millwright.env` to the harness's
headless run, such as `pi -p`, and `MW_AUDIT_AGENT_KEEP` to the agent's
install and model login under the home, when they are there, and
`MW_AUDIT_AGENT_ENV` to the variables its model login needs (such as
`ANTHROPIC_API_KEY`), since no other variable of the pass reaches it. The agent runs
in a bubblewrap sandbox with none of the pass's credentials; the host needs
bubblewrap 0.8 or newer able to make user namespaces, or no audit runs (78).
The agent prints its findings; the pass files them. The skill's "One audit" says what the command leaves out. An
idle-slot audit once closed the very pull request it audited, from a shell
that held the session's `gh` (#1159).
