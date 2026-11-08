# Night guard: implementation plan

> **For agentic workers:** each part below is one issue and one pull request
> from main, sized for one cycle. Use superpowers:subagent-driven-development
> or superpowers:executing-plans within a part. Steps use checkbox syntax.

**Goal:** an idle millwright patrols the industry's repositories for
published vulnerabilities in their locked dependencies, from a local copy
of the advisory data and a pinned scanner run in a sandbox, and files what
reaches us in the private backlog with the fix.

**Architecture:** a new crate, `crates/patrol`, holds the pins, the
settings it reads, the sync, the scan, the record and the choice of the
next target. Its decisions (parsing the scanner's output, severity, which
target is due) are pure functions with their own tests. It builds one
program, `industry-patrol`, which the workshop's container is given beside
`industry-mcp` and `industry-millwright`. The skill side is a section of
`skills/millwright-audit/` and a change to `millwright-triage`. tehas is
not changed.

**Tech stack:** Rust, rusqlite (bundled, as the other crates), `zip` for
the copy, OSV-Scanner v2 as a pinned binary, the millwright's bash scripts
for the skill.

**Spec:** `docs/specs/2026-11-08-night-guard.md`. The owner's answers are
on #675. An owner answer holds until he decides otherwise: where a spec
question would change one (questions 2 and 6), the parts build his answer,
not the recommendation. Only questions 3, 4 and 5 may go ahead on their
recommendation.

## Global constraints

- tehas is unchanged (AGENTS.md rule 1).
- Fail closed (rule 2): no `[patrol]`, a target not listed, a factory's
  product without `product = true`, a scanner whose sha256 differs, a copy
  over 7 days old, a sandbox that cannot be made, or output that does not
  parse stops the command before it reports anything. It never reports
  "nothing found" when it could not look.
- No cycle is stopped by a patrol (rule 3). It is idle work, and yields to
  the line.
- Parsing, severity and the choice of target are pure functions (rule 4):
  no network, clock or files. The clock is passed in.
- The scanner is trusted only through its pin: the sync checks the sha256
  and the SLSA provenance of a binary it downloads, and every scan checks
  the sha256 again. A failed check keeps the binary already there.
- No secrets (rule 5): the sync has no credentials, the scan has an empty
  environment. A visibility read uses the pass's existing GitHub access.
- Nothing merges on its own (rule 6). A patrol never pushes, labels or
  merges.
- The copy keeps only records with an allowed prefix (`RUSTSEC-`,
  `GHSA-`); every finding carries the advisory's id and source link.
- Findings stay in the backlog under the triage rule; only #680 routes an
  approved fix for a private repository to its tracker.
- Plain direct prose in help text and comments, short sentences, no em
  dashes.

## Review focus

1. A scan that could not look never says "nothing found" (part 1 tests
   `a_scanner_error_reports_nothing`,
   `an_unparsed_output_reports_nothing`).
2. The scanner runs with no network and no credentials (part 1 test
   `the_scan_environment_is_empty`; part 3 test
   `the_build_runs_without_network`).
3. A source outside the allowed prefixes never enters the copy (part 1
   test `the_sync_drops_other_prefixes`).
4. A factory's product is refused until its setting allows it (part 1
   test `a_product_is_refused_by_default`).
5. A repository whose visibility cannot be read counts as public (part 6
   `test.sh` cases).
6. A downloaded scanner replaces the old one only when its sha256 and its
   provenance both check (part 1 tests `a_bad_provenance_stops_the_sync`,
   `a_missing_provenance_stops_the_sync`).

## Owner steps, outside any part

- Merge the spec and this plan. Decide the spec's questions 2 (`MAL-`) and
  6 (tehas-polyfill) when he wants either change: until then his answers
  hold. Answer questions 3, 4 and 5 or let their recommendations stand.
- Add `[patrol]` to `industry.toml` in the settings repository once part 1
  is released, with the targets of the trial.
- Approve the trial's record on #681 before any factory's `[patrol]
  product = true`.

## Order

```
1 copy and scan ─┬─ 2 next target ─ 4 patrol skill ─┬─ 5 trial ─ 6 test set
                 └─ 3 reach                          │
#680 private trackers (from main) ───────────────────┘
```

Part 1 and #680 are independent pull requests from main once this plan has
merged. None is stacked on another: a part that waits starts from main once
the parts before it have merged.

## Part 1 (#676): the copy and the scan

**Files:**
- Create: `crates/patrol/Cargo.toml`, `src/lib.rs` (types, pins, allowed
  prefixes), `src/settings.rs`, `src/copy.rs` (sync and index),
  `src/scan.rs` (the run), `src/parse.rs` (pure), `src/sandbox.rs`,
  `src/provenance.rs` (the `slsa-verifier` call),
  `src/main.rs`
- Modify: `crates/settings/src/lib.rs` (`[patrol]` in `industry.toml` and
  `factory.toml`, the module's settings comment), `example/industry.toml`
- Modify: `crates/industry/src/workshop.rs` (`PROGRAMS`), the release's
  list of programs
- Test: `crates/patrol/tests/`, with recorded OSV-Scanner output, a
  small OSV zip of each ecosystem, and a provenance file that verifies and
  one that does not, as fixtures; `crates/settings/tests/`

**Interfaces:**
- Produces: `Pin { version, sha256_amd64, sha256_arm64 }` for the
  scanner and for `slsa-verifier`, and `ALLOWED` as constants; `Candidate { advisory, source_url, package, version,
  ecosystem, lockfile, fixed: Option<String>, severity_inputs }`;
  `parse::candidates(&[u8]) -> Result<Vec<Candidate>, ParseError>`;
  `Copy::open(dir) -> Result<Copy>` with `age(now)` and `index()`;
  `industry-patrol sync` and `industry-patrol scan <owner/repo> --clone
  <dir> [--json]`.

- [ ] Tests: `parse_reads_recorded_output`;
  `an_unparsed_output_reports_nothing`; `a_scanner_error_reports_nothing`;
  `an_unknown_target_is_refused`; `a_product_is_refused_by_default`;
  `no_patrol_section_stops`; `a_wrong_sha256_stops_the_scan`;
  `a_missing_scanner_stops_the_scan`; `a_copy_over_seven_days_stops`;
  `the_sync_drops_other_prefixes`; `a_failed_sync_keeps_the_old_copy`;
  `an_unread_lockfile_is_not_covered`; `no_lockfile_stops_the_scan`;
  `the_scan_environment_is_empty`; `the_scan_reads_the_newest_tag`;
  `a_bad_provenance_stops_the_sync`; `a_missing_provenance_stops_the_sync`;
  `a_wrong_verifier_sha256_stops_the_sync`;
  `a_failed_scanner_check_keeps_the_old_binary`.
- [ ] Sync: download each ecosystem's `all.zip`, filter, write beside the
  old copy, then rename into place. Download KEV. Download the scanner
  only when the pin changed, with the release's `multiple.intoto.jsonl`.
  Check its sha256, then check the provenance with the pinned
  `slsa-verifier verify-artifact` (its own sha256 checked first) against
  `github.com/google/osv-scanner` and the pinned tag. Move the new binary
  into place only when both pass; any failure stops the sync and keeps
  the old binary.
- [ ] Scan: check the pin, check the copy's age, make the sandbox (as the
  spec's open question 3 is answered), run `osv-scanner scan source
  --offline --format json` on the clone at its newest tag, parse.
- [ ] Implement, run `cargo test -p patrol -p settings`, run it on this
  repository's own clone, commit.

## Part 2 (#677): which target to patrol next

**Files:**
- Create: `crates/patrol/src/record.rs` (`record.db`),
  `src/next.rs` (pure)
- Modify: `crates/patrol/src/main.rs`
- Test: `crates/patrol/tests/next.rs`, `tests/record.rs`

**Interfaces:**
- Produces: `Record { target, tag, copy_synced_at, lockfiles:
  BTreeMap<String, Sha256>, filed: Vec<String> }`;
  `next::due(records, index, hashes) -> Option<Target>`;
  `industry-patrol next` and `industry-patrol done <target> <copy-date>
  <lockfile>=<sha256>... [backlog#n ...]`.

- [ ] Tests: `never_patrolled_comes_first`;
  `a_changed_lockfile_is_due`; `an_added_or_removed_lockfile_is_due`;
  `a_new_advisory_for_a_package_is_due`;
  `a_changed_advisory_for_a_package_is_due`;
  `an_advisory_for_another_package_is_not_due`;
  `most_new_advisories_first`; `nothing_due_names_none`;
  `a_product_is_never_named_without_its_setting`.
- [ ] Implement, run `cargo test -p patrol`, commit.

## Part 3 (#678): drop what our code does not reach

**Files:**
- Modify: `crates/patrol/src/scan.rs`, `src/parse.rs`, `src/sandbox.rs`
- Test: `crates/patrol/tests/reach.rs`, recorded output with call
  analysis

**Interfaces:**
- Produces: `Reach { Reached, NotReached, Unknown }` on each candidate.
  Unknown counts as reached everywhere it is read.

- [ ] Tests: `call_analysis_marks_not_reached`;
  `no_analysis_is_unknown`; `unknown_counts_as_reached`;
  `the_build_runs_without_network`; `the_build_sees_no_secrets`.
- [ ] The crates a build needs are fetched by `cargo fetch --locked` in
  the sync step for that target (network, no credentials, nothing built),
  so the build in the sandbox runs offline.
- [ ] Implement, run `cargo test -p patrol`, commit.

## Part 4 (#679): the patrol in `millwright-audit`

**Files:**
- Create: `skills/millwright-audit/patrol.md`
- Modify: `skills/millwright-audit/SKILL.md` (when to patrol, a link),
  `skills/millwright/adapters/tehas/audits.md` (the patrol's targets)
- Test: `skills/millwright/scripts/test.sh`

**Interfaces:**
- Consumes: `industry-patrol sync`, `next`, `scan --json`, `done`;
  `mw-mem audit start <target> patrol <copy-date>`; `file-issue new ...
  security`.
- Produces: the severity function, `patrol::severity(cvss, kev, reach,
  plain_bump) -> Severity`, pure, in `crates/patrol/src/severity.rs`,
  called by `scan --json` so the skill reads a level rather than working
  one out.

- [ ] Tests (Rust): `cvss_bands`; `no_score_is_medium`;
  `kev_is_at_least_high`; `not_reached_plain_bump_is_low`;
  `kev_and_not_reached` (as the spec's open question 4 is answered);
  `an_unscorable_vector_is_no_score`.
- [ ] Tests (`test.sh`): the lock refuses a second patrol of one target;
  a patrol comes before an audit when `next` names a target; the line
  comes before both.
- [ ] The skill text: when, the lock, one patrol (scan, read the calling
  code, check, write the fix), filing, end. Read only.
- [ ] Implement, run `scripts/verify.sh`, commit.

## Part 5 (#681): a trial on tehas-industry

No code. Two weeks of patrols on the trial's targets, recorded on #681:
patrols run, candidates, dropped as not reached, dropped as not shown,
filed; what triage approved and what a cycle built; any pass a patrol
delayed; false findings by why. The owner approves the record before any
factory's product is patrolled.

## Part 6 (#682): a test set, then a model

**Files:**
- Create: `crates/patrol/tests/fixtures/set/` (advisories with their
  answers), a scoring test or command

- [ ] The set from #681 and from our lockfiles' history: for each, "is it
  reached" and "what fixes it", with the right answer.
- [ ] Score the session's model and each candidate model on it. The owner
  chooses.

## Beside the parts: #680, private trackers

From main, after this plan. `file-issue` learns each component's
visibility (the spec's "What 'private repository' means to the code":
an error or a missing value is public), and `millwright-triage` may route
an approved security finding of a private repository to its own tracker.
Its tests are `test.sh` cases for private, public and unreadable.
