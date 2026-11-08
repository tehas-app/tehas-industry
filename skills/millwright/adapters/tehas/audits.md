# tehas: audits

Read with `../../../millwright-audit/SKILL.md`.

## Targets

Set `MW_AUDIT_TARGETS` in the factory's `millwright.env` to the components
worth auditing, as words of `MW_COMPONENTS` (`"pi-rukas tehas"`). Audit the
newest release tag: tehas's `vX.Y.Z`, and for pi-rukas the newest tag of the
line the host follows (`PI_RUKAS_FOLLOW` in `host/versions.env`).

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
a cycle's workspace, and runs nothing on the factory host.
