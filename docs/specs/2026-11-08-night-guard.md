# Night guard: a patrol for vulnerabilities in our dependencies

Withdrawn by the owner's decision of 2026-11-25, which dropped the night
guard from 2.0, removed in #1776. Its job goes to tehas-plugin-guard's
dependency advisories in 2.1. Nothing below is built any more; it stays as
the record.

Date: 2026-11-08. Status: built, as `crates/patrol` and `industry-patrol`
(plan `docs/plans/2026-11-08-night-guard.md`). The
owner's answers of 2026-11-08 on issue #675 are written in as decided;
the questions the draft left open were decided the same day, under
"Decided on 2026-11-08".

A patrol looks for published vulnerabilities in what our repositories
depend on, files what reaches us in the private backlog, and proposes the
fix. It is idle work of the millwright, beside the audits of
`millwright-audit`, and never takes the line from queued work. The epic,
#683, is the brief.

## Why

No repository of the industry runs cargo-deny, cargo-audit, OSV or an
image scan. A check in CI (#684) covers what is merged, at the time it is
merged. It does not cover the day after: a dependency becomes vulnerable
the day an advisory is published, with no change on our side.

The audit lenses do not cover it either. A lens reads our own code and
runs again when that code moves. A patrol is due when an advisory is
published or a lockfile changes, so it picks its target by those, not by
the oldest lens.

## Goals

- Find published advisories that name a locked dependency of a target, at
  the target's newest release.
- Drop what our code never reaches, and say so, rather than hide it.
- File each finding that holds in the backlog, with the fix: the version to
  move to, or the patch.
- Patrol a target again only when something changed: a lockfile, or the
  advisories for its packages.
- Give the same result for the same inputs: the data is a local copy, the
  scanner a pinned binary.

## Non-goals

- Scanners in the repositories' CI. That is #684 and its siblings in the
  other repositories, apart from this epic.
- The sandbox image and the host's platform packages. The Linux
  distribution feeds are out until image scanning is taken up.
- Starting a patrol at once for a known-exploited advisory. A KEV entry
  raises a finding's severity; it does not start a patrol.
- Changes to tehas (AGENTS.md rule 1).
- Choosing a model of our own for the patrol. That is #682, after a test
  set.

## Anti-goals

- Sending our dependency tree anywhere. npm audit and pip-audit are out for
  that reason: they send it to a registry.
- Reporting "nothing found" when the patrol could not look.
- A finding filed as a maybe. What cannot be shown at the commit read is
  dropped.
- A public tracker, branch or pull request that shows a weakness before it
  is fixed.

## The scanner

**OSV-Scanner v2** (owner, 2026-11-08). One scanner for both ecosystems:

- It reads `Cargo.lock`, `package-lock.json` and `bun.lock` (the text
  lockfile of Bun 1.2 and later). The current release, v2.7.0 of
  2026-10-12, lists `bun.lock` among its lockfiles and ships the extractor
  for it. It does not read `bun.lockb`, the older binary lockfile.
- `--offline` scans against a local copy and sends nothing anywhere. It
  reads the copy from `OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY`, laid out as
  `osv-scalibr/<ecosystem>/all.zip`.
- Its call analysis for Rust serves #678. It builds the target, running
  every `build.rs`, so the build runs in the scan's sandbox, offline:
  `industry-patrol sync --target OWNER/NAME --clone DIR` fetches the crates
  first with `cargo vendor --locked`, which builds nothing, and the scan
  builds from them with the `[patrol] toolchain`. The analysis matches
  function names in Rust's legacy symbol form, so the build asks for it
  (`-Csymbol-mangling-version=legacy`, with `RUSTC_BOOTSTRAP=1` for a
  stable rustc); under the default v0 form it misses the methods of
  generic types. No toolchain, no crates fetched for the tag, or a build
  that failed or could not be read leaves reach unknown, and the scan says
  why. So does a workspace with no binary, read from its `Cargo.toml`
  files, or one whose files the scan cannot follow: the analysis then saw
  only libraries, whose callers reach them through their public API.

cargo-deny stays in CI only (#684).

A lockfile the scanner cannot read is **not covered**. The scan says so by
name and the patrol reports it. It is never skipped in silence. A target
with no lockfile the scanner reads is refused.

### Supply chain

Trivy's release was compromised in March 2026 (GHSA-69fq-xp46-6x23). Its
code was not the flaw; its release path was. So the patrol trusts a
release only through what is committed here:

- The scanner's version and the sha256 of its Linux binary for each
  architecture are constants in `crates/patrol`. Changing them is a
  reviewed pull request.
- The sync downloads the binary from the release, checks its sha256
  against the constant, and keeps it in the patrol's folder. A mismatch
  stops the sync and keeps the binary already there.
- Every scan checks the sha256 again before it runs the binary. A binary
  that is missing or does not match stops the scan.
- The sync checks the binary's signature too (owner, 2026-11-08: "plus
  its signature if releases publish one"). OSV-Scanner's releases publish
  SLSA provenance (`multiple.intoto.jsonl`) beside
  `osv-scanner_SHA256SUMS`. When the sync downloads a binary, it downloads
  the provenance from the same release and checks it with `slsa-verifier
  verify-artifact`, against the source repository
  `github.com/google/osv-scanner` and the tag of the pinned version. Only a
  binary that passes both the sha256 and the provenance check replaces the
  one in the patrol's folder.
- `slsa-verifier` is pinned the same way: its version and the sha256 of its
  Linux binary for each architecture are constants in `crates/patrol`, and
  the sync checks that sha256 before it runs it.
- A provenance file that is missing, does not verify, or names another
  source or tag stops the sync and keeps the binary already there. So does
  a verifier that is missing, does not match its sha256, or cannot run. The
  scan does not check the provenance again: the sha256 it checks before
  every run stands for the binary whose provenance the sync checked.

## The advisory data

**OSV, only the ecosystems we use** (owner, 2026-11-08). Each source comes
with its licence:

| Source | Ecosystem | Licence | In |
| --- | --- | --- | --- |
| RustSec (`RUSTSEC-`) | crates.io | CC0 | yes |
| GitHub Advisory Database (`GHSA-`) | crates.io, npm | CC-BY 4.0 | yes |
| CISA Known Exploited Vulnerabilities | a severity signal only | CC0 | yes |
| OpenSSF Malicious Packages (`MAL-`) | npm | Apache 2.0 | yes |
| PyPI, Go | not used by our targets | CC-BY 4.0 | no |
| Debian, Ubuntu, Alpine | distribution packages | Ubuntu and Alpine CC-BY-SA 4.0 | no, until image scanning |
| Chainguard | images | CC-BY-NC-ND | no, until image scanning |
| EPSS | a score | no licence found for copying | no |
| NVD | everything | | no |

### Licences

CC0 and CC-BY 4.0 allow copying and commercial use, client work included
(owner, 2026-11-08). For CC-BY 4.0, the attribution is that every finding
carries the advisory's id and its source link. The copy stays inside the
industry: it is not published, not served and not passed on.

The sync keeps only records whose id has an allowed prefix (`RUSTSEC-`,
`GHSA-`, `MAL-`) and drops the rest. OSV's per-ecosystem files mix sources, so a
source nobody read the licence of could otherwise come in with them. The
allowed prefixes are a constant in `crates/patrol`, beside the table above
in its doc comment.

### One copy per industry host

The millwright's sessions run in the workshop's container, one per
industry host. The copy lives there, in the patrol's folder
(`/var/lib/industry-workshop/patrol`), and every factory's patrol reads it.

```text
/var/lib/industry-workshop/patrol/
  bin/osv-scanner             the pinned binary, its provenance checked
  bin/slsa-verifier           the pinned verifier
  osv/osv-scalibr/crates.io/all.zip
  osv/osv-scalibr/npm/all.zip   filtered to the allowed prefixes
  kev.json                    CISA KEV, as downloaded
  copy.json                   when it was synced, and per advisory its
                              modified time and the packages it names
  record.db                   what each target was last patrolled against
```

- **Sync** has the network and no credentials. It downloads each
  ecosystem's `all.zip` from OSV's bucket over HTTPS, filters it, and
  writes the new copy beside the old one, then moves it into place, so a
  scan never reads half a copy. It downloads KEV and, when the pin changed,
  the scanner and its provenance, and checks both before the new binary
  replaces the old one.
- **Age.** A patrol syncs first when the copy is over 24 hours old. A scan
  refuses a copy over 7 days old. There is no timer and no cron: a patrol
  is the only thing that syncs.
- `copy.json`'s index is what tells a patrol which advisories are new or
  changed since a target's last patrol (see "The record a patrol keeps").

## The scan

The scan reads the target at its newest release tag, or its default branch
when it has no release, from a clone of its own. It never writes there.

It runs **in a sandbox**: no network, no credentials, no tokens in its
environment (owner, 2026-11-08). In detail:

- The environment is cleared. Only `PATH`, a scratch `HOME`, a scratch
  `TMPDIR` and `OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY` are set.
- It has no network. A sandbox that cannot be made stops the scan; it does
  not fall back to a scan with the network.
- It cannot read the workshop's secrets, gh's files or the settings clone.
- The clone and the copy are read-only to it. It writes to its scratch
  folder only.

How the sandbox is made is decided question 3: a user of its own, one
sudo rule, a network namespace of its own, root only until the drop. The rules above are what the
code tests. They matter most for #678: Rust call
analysis builds the target, and a build runs `build.rs` and proc macros of
every dependency, which is code from outside.

The scan's output is parsed into candidates by a pure function. One
candidate per advisory and package version and lockfile.

## The targets and their lockfiles

The first version covers Cargo and npm/bun (owner, 2026-11-08):

| Target | Visibility | Lockfiles |
| --- | --- | --- |
| tehas-industry | private | `Cargo.lock` |
| tehas-warehouse | private | `Cargo.lock` |
| tehas | public | `console/Cargo.lock`, the npm lockfiles under `host/` |
| pi-rukas | public | `bun.lock` |
| tehas-polyfill | public | `bun.lock` |

tehas-lab has no lockfile, so it is not a target: a patrol of it would be
refused. tehas-polyfill was added for the trial (decided question 6).

The table names what each target has today, for the trial. The scan does
not trust it: it finds the lockfiles in the clone, and reports each it
cannot read as not covered.

**A factory's product is not a target** until the trial on #681 is
recorded and the owner approves it (owner, 2026-11-08). The code refuses
it until a setting in that factory's `factory.toml` allows it. The setting
is off by default.

### Settings

```toml
# industry.toml
[patrol]                       # optional; without it every patrol command
                               # stops with "no [patrol] in industry.toml"
targets = [                    # the repositories a patrol may scan; any
  "tehas-app/tehas-industry",  # other is refused
  "tehas-app/tehas",
]
toolchain = "/opt/rust"        # optional: a Rust toolchain's folder, its
                               # bin holding cargo and rustc, readable by
                               # the sandbox's user; without it reach is
                               # unknown for every Rust candidate

# factories/<project>/factory.toml
[patrol]
product = false                # optional, false by default: the factory's
                               # own repository may be patrolled
```

A repository named twice, a name that is not `owner/name`, or an unknown
key stops the settings loading (AGENTS.md rule 2). Which millwright
components map to which repository stays the skill's (`MW_COMPONENTS`,
`MW_AUDIT_TARGETS`); the code checks the repository, not the word.

A target need not be a factory. The workshop keeps a token of the patrol's
own for the clone: code read over the targets of the owner the factories'
token is minted on, renewed like the others and named to the session as
`MW_PATROL_GH`. The session's own token covers the factories alone, so
without it a private target that is no factory, such as tehas-warehouse,
cannot be cloned. A target of another owner is cloned without a token,
which reads only a public repository.

## What a finding carries

A candidate the session checks and files becomes a finding. It carries
(owner, 2026-11-08):

- the advisory's id and its source link (the attribution);
- the package and its version;
- the lockfile and the target, at the tag read;
- reached, not reached or unknown (#678). Unknown counts as reached;
- the fixed version, or the patch, with what that version changes besides
  the fix (its changelog, read by the session).

### Severity

The backlog's four levels, worked out by a pure function:

1. From the advisory's CVSS base score: 9 or more critical, 7 to 8.9 high,
   4 to 6.9 medium, under 4 low. No score given: medium.
2. On KEV: at least high.
3. Not reached, and fixed by a plain version bump: low.

Where 2 and 3 meet, 2 wins: high (decided question 4). Where an advisory gives only a
CVSS vector, the score is computed from it; a vector the code cannot score
counts as no score.

Every finding is filed with `security` as the last word of `file-issue
new`, and follows the triage rule ("Security findings stay private"):
it stays in the backlog, and its verdict is the owner's. #680 changes where
an approved fix goes for a private repository.

## The record a patrol keeps

One row per target (#677), in `record.db` beside the copy:

- the release tag scanned (or the default branch's commit);
- the copy's sync time;
- a sha256 per lockfile read;
- a sha256 per lockfile found and not covered;
- the backlog items it filed.

`industry-patrol done` records the target's last scan. It takes every
lockfile that scan read, and may take the ones it found and did not read,
each with the sha256 the scan gave. It refuses any other file or hash.

A target is **due** when:

- it was never patrolled, or
- a lockfile's sha256 at its newest tag differs from the record, or a
  lockfile was added or removed, whether the scanner reads it or not, or
- the copy has an advisory, new or changed since the recorded copy, that
  names one of the target's packages.

Never patrolled comes first, then the most new or changed advisories. The
choice is a pure function: the record, the copy's index and the target's
lockfile hashes are read outside it and passed in.

The record is the industry's, in Rust, not in `mw-mem`. `mw-mem audit
start <target> patrol <copy-date>` is still the lock, so two sessions never
patrol one target at once.

## What "private repository" means to the code

`private` from the GitHub API (`GET /repos/{owner}/{repo}`), read once per
pass (owner, 2026-11-08). An error, a missing value, or an answer that does
not read counts as **public**. Only a plain `"private": true` makes a
repository private.

The concierge reads visibility the same way and treats an unclear answer
as private, because there "private" is the safe side. For the patrol the
safe side is public: a finding about a repository wrongly seen as private
could be routed to its tracker. The two reads stay apart, each with its
own safe side.

## Failure, and what it does

| What fails | What happens |
| --- | --- |
| no `[patrol]`, or a target not in `targets` | the command stops before it reads anything |
| a factory's product without `product = true` | refused |
| the scanner missing, or its sha256 differs | the scan stops; the sync keeps the binary it had |
| a downloaded scanner's provenance missing or not verified, or the verifier missing, mismatched or failing | the sync stops and keeps the binary it had |
| the copy over 7 days old, or missing | the scan stops |
| the sync cannot reach a source | the sync stops and keeps the old copy; the scan still runs on it while under 7 days |
| the sandbox cannot be made | the scan stops |
| a lockfile the scanner cannot read | reported as not covered, by name |
| no lockfile the scanner reads | the scan stops |
| the scanner exits with an error, or its output does not parse | the scan stops; nothing is reported as found or not found |
| visibility cannot be read | public |

## Later

- Image scanning, and with it the distribution feeds and their licences.
- A patrol started at once by a KEV entry.
- A model of its own, chosen on the test set of #682.
- Public repositories' security fixes: the method proposed on #683 (a
  draft repository security advisory and its temporary private fork),
  once the owner decides.

## Decided on 2026-11-08

The owner approved the recommendations on questions 2 to 6 on
2026-11-08, after this spec was first drafted. They are written in above.

1. **The scanner's provenance.** The sync checks it in code whenever it
   downloads a binary (see "Supply chain"). A weaker way was considered,
   where the person who changes the pin runs `slsa-verifier` and puts its
   output in the pull request, and the code never checks provenance. It
   is not the plan.
2. **Malicious package records.** `MAL-` is an allowed prefix. OpenSSF's
   records (Apache 2.0) name packages published to steal or to run code.
   Apache 2.0 allows copying and commercial use with its notice, which a
   finding's source link and a `NOTICE` line in the patrol's folder give.
   A malicious package is the case where reach does not matter:
   installing it is the harm.
3. **How the sandbox is made.** A user of its own in the workshop's
   container (`patrol-scan`), which owns nothing and cannot enter the
   workshop's state. The workshop's user starts it through one sudo rule
   for one program, `industry-patrol sandbox`, which runs as root only to
   make a network and mount namespace of its own (`unshare --net
   --mount`), then drops to that user with no capabilities (`setpriv`)
   before it runs the scanner. The container denies the user the user
   namespace it would need to do this alone. The
   other way, a transient systemd unit with `PrivateNetwork=`,
   `DynamicUser=` and `InaccessiblePaths=`, needs root for every scan.
4. **KEV and not reached.** An advisory on KEV whose code we do not reach,
   fixed by a plain bump, is high. Known exploitation is a fact; our call
   analysis is an estimate, and it can miss a path (a trait object, a
   macro, code called from a build script).
5. **Where the patrol's commands live.** A program of its own,
   `industry-patrol`, built from `crates/patrol` and added to the programs
   the workshop is given, with the verbs the issues name
   (`industry-patrol sync`, `scan`, `next`, `done`). The issues' `industry
   patrol ...` means this program.
6. **tehas-polyfill** is a target for the trial, filed to the backlog
   only like the other public targets.
