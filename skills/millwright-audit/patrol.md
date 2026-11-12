# Millwright: a patrol of a target's dependencies

Read with `SKILL.md`. A patrol looks for published vulnerabilities in what a
target depends on, checks which reach our code, and files what holds in the
private backlog with the fix. The spec is
`docs/specs/2026-11-08-night-guard.md` of tehas-industry.

A lens reads our own code and runs again when that code moves. A dependency
becomes vulnerable the day an advisory is published, with no change on our
side. So a patrol picks its target by new advisories and changed lockfiles,
not by the oldest lens.

## What it needs

- `industry-patrol` on `PATH` (`command -v industry-patrol`). Without it
  there is no patrol. Say so in the report, in these words:
  "no patrol: industry-patrol is not on PATH", and go on to the audits. Do
  not build it, download it or look for another scanner.
- `[patrol]` in the industry's `industry.toml`. Every `industry-patrol`
  command stops with "no [patrol] in industry.toml" without it: say so in
  the report and go on to the audits.

A command that exits 1 stopped before it reported anything. It never means
"nothing found". Report what it said, end the lock as `abandoned` if one
was taken, and go on to the audits.

## The targets

`[patrol] targets` in `industry.toml` names the repositories a patrol may
scan, as `owner/name`. `industry-patrol` refuses any other. A factory's own
product is not a target until its `factory.toml` says `[patrol] product =
true`; `industry-patrol next` leaves it out and `scan` refuses it. Do not
work around a refusal.

The component a finding is filed under is the word of `MW_COMPONENTS` whose
repository is the target. A target with no word there is not filed: report
it, and the owner adds the word.

## Which target

1. **Sync.** `industry-patrol sync`. It brings the advisory copy up to date
   and prints when the copy was synced (`the copy was synced at
   2026-11-08T12:00:00Z`): that time is the copy date of this patrol. A
   sync that cannot reach a source keeps the old copy and says so; a scan
   still runs on a copy under seven days old.
2. **Clone.** Each target is read from a clone of the session's own, in its
   scratch folder: `GH_CONFIG_DIR="${MW_PATROL_GH:-$GH_CONFIG_DIR}" gh repo
   clone <owner/name> <dir>`, or `git -C <dir> fetch --tags` with the same
   `GH_CONFIG_DIR` on one already there. `MW_PATROL_GH` holds the patrol's
   own token, which reads every target of the industry's owner, private
   ones that are no factory included; the session's own token covers the
   factories alone. Never the host's checkout, a cycle's workspace or the
   settings clone.
3. **Next.** `industry-patrol next --clone <owner/name>=<dir> ...`, one
   `--clone` per target. It prints the target that is due, or nothing, and
   says why on stderr. Nothing due: no patrol this time, go on to the
   audits.

## The lock

`mw-mem audit start <owner/name> patrol <copy-date>` prints the lock's id.
It exits 1 when a patrol of that repository runs already, from any factory
of the industry: do not patrol it then, go on to the audits. The target is
the repository as `industry-patrol next` printed it, not the component's
word, so every factory takes the same lock.

The lock is all `mw-mem` holds. What a patrol read and filed is recorded by
`industry-patrol done`.

## One patrol

1. **Fetch the crates.** For a target with a `Cargo.lock`, when
   `industry.toml` sets `[patrol] toolchain`: `industry-patrol sync --target
   <owner/name> --clone <dir>`. It fetches what the scan's build needs and
   builds nothing. Without it, reach is unknown for every Rust candidate.
2. **Scan.** `industry-patrol scan <owner/name> --clone <dir> --json`, saved
   to a file in the scratch folder. It reads the target at its newest
   release tag, in a sandbox with no network. It gives the tag and commit
   read, `copy_synced_at`, the lockfiles read with their sha256,
   `not_covered` (lockfiles the scanner cannot read, with their sha256
   too), `reach_note` (why reach is unknown) and the candidates. Each
   candidate has the advisory and its `source_url`, the package, version
   and lockfile, `fixed`, `reach` (`reached`, `not_reached` or `unknown`)
   and `severity`.
3. **Read the calling code.** For each candidate that is `reached` or
   `unknown`, check out the commit the scan read in the clone and read the
   code that calls the dependency. Check the advisory's claim against it:
   which function or feature it names, whether our code calls it, and with
   what input. Run it when the claim is about behaviour. Unknown counts as
   reached: it is read, not dropped.
4. **Drop what cannot be shown.** A candidate whose claim does not hold at
   the commit read is dropped, and the report says why. It is not filed as a
   maybe. A `not_reached` candidate is not read; the report names it as
   dropped, not reached.
5. **Write the fix.** The version to move to (`fixed`, or the advisory's),
   and what else that version changes, from its changelog or release notes.
   When no version fixes it, the patch: the change to our code that stops
   the call, or the dependency to replace.

## Filing

For each finding that holds, one finding each:

1. **Search first.** `file-issue search <words>` with the advisory's id, and
   again with the package's name. A finding filed already, under any lens,
   by any factory's session, is not filed again.
2. **File.** `file-issue new <component> <severity> <title> <body-file>
   security`. The severity is the candidate's `severity` from the scan, not
   one worked out by hand. The title names the change, not the weakness
   ("move `idna` to 1.0.0 in Cargo.lock"). The body says:
   - the advisory, its id and its source link (the attribution its
     licence asks for);
   - the dependency, its version, the lockfile, and the target at the tag
     and commit read;
   - how it is reached: the calling code, by file and line, or that reach
     is unknown and why;
   - how it was shown;
   - the fix, with what that version changes besides it.

Every finding stays in the backlog and its verdict is the owner's
(`../millwright-triage/SKILL.md`, "Security findings stay private").
Where an approved fix goes is triage's: for a private component's
repository, an ordinary issue in its own tracker once the owner approves the
row (`file-issue visibility <component>` decides, and a repository it cannot
read counts as public); for a public one, the owner routes it.

## The end

1. `industry-patrol done <owner/name> <copy-date> <lockfile>=<sha256> ...
   <backlog#n> ...`: the copy date as the scan gave it (`copy_synced_at`),
   every lockfile and sha256 the scan read and every one in `not_covered`,
   and each backlog item filed.
2. `mw-mem audit end <id> done "<backlog#n ...>"`, naming what was filed,
   or nothing. A patrol cut short is `abandoned` and is not recorded with
   `done`, so its target stays due.

## Read only

A patrol reads a clone of its own and runs the scanner only through
`industry-patrol`, in its sandbox. It never pushes, opens a pull request,
labels or comments on a component's tracker. What it writes is backlog
issues, through `file-issue`.

## Report

One line per patrol: the target, the tag read, the copy date, the
candidates, how many were dropped as not reached and as not shown, the
lockfiles not covered, and the backlog items filed, or "nothing found".
