# Flow in industry, production in the factory

2026-11-04. From the throughput review of the same day. Owner's direction:
the work organisation and flow features are industry's; the factory makes
each cycle finish, green. Prune duplicates hard. tehas and tehas-industry
ship each step as a pair of releases.

## What the review found

Measured on one installation's three factories, from cycle history and GitHub.

| | 10-24..30 | 10-31..11-04 |
|---|---|---|
| Cycles that ended clean | 28 | 3 |
| Bot pull requests opened per day (tehas) | 8-19 | 2-7 |
| Starts by the chat millwright | n/a | 0 |

On 11-04 05:25Z: 0 of 8 slots ran.

1. **tehas-tehas drained for 10 hours.** An upgrade failed in `tehas setup`
   (main unformatted, fixed by tehas#1473). The retry that later succeeded
   read the drain as a person's and kept it. Fixed by #391.
2. **Every start waited on the owner.** The foreman hardcodes
   `MW_GRANT=millwright`, and no factory set `TEHAS_MILLWRIGHT_FEED` or
   `TEHAS_MILLWRIGHT_EPICS`. Under the grant the millwright cannot requeue
   after a park, cannot retry a cycle it fed, and voids an approval by
   editing a body. About 90% of cycles park, so almost every cycle needed a
   person. tehas-industry held 68 tickets waiting for a label. The chat
   sessions spent their shifts on audits, triage plans and 64 open asks.
   Settings in tehas-settings#39.
3. **Finished pull requests parked.** `lens-fix-reposition` (14 to 32,
   false: the round-1 fix is already pushed; tehas#1482),
   `child-timeout:adversarial` (2 to 16, a 30 min bound on second passes;
   tehas-settings#39), `intent-park` (9 to 20, planner open points and
   strict premise checks).
4. **Two owners for one state.** PR titles are written by tehas
   (`pr_title.rs`) and by `factory titles`. Holds on new work are in both:
   the dispatcher's `TEHAS_MAX_AWAITING` and the open-pull-request skip,
   and the millwright's "stop feeding when the line waits on merges",
   reserved-in-review and overlap blocks on `pull #n`. None clears without
   a merge. The refresh is scheduled in tehas, and the millwright's
   takeover waits 12 hours for it to decline. On factories where it was
   off, every conflict became an owner ask.

## The split

The factory is an appliance. It takes an approved issue and runs one cycle
to a green pull request, or parks with the failing line. It answers what
it is doing. It does not decide what runs next, how much work may wait, or
which pull request needs care.

Industry decides flow. It decides what starts, in what order, how much may
wait for review, when a pull request is refreshed, and what a person must
see. The millwright is industry's agent for this. Its policy lives in Rust
(`crates/queue`, `crates/millwright`), and the skill holds only judgement.

| Concern | Today | After |
|---|---|---|
| Who may start work | tehas: allowed labellers, millwright grant, feed, epics, retry count, park hold lifts | tehas: one rule, a `tehas:ready` from an allowed labeller. The millwright's App is an allowed labeller. Industry decides what it readies |
| WIP limit | tehas `TEHAS_MAX_AWAITING`, plus the millwright's merge-wait rule | industry's allowance (`tehas limit set`) counts what waits for review. One rule |
| Refresh of conflicting pull requests | tehas timer and scheduler, plus millwright takeover after 12 h | tehas verb `tehas refresh <issue>` runs one refresh cycle. Industry calls it when GitHub says a factory pull request conflicts |
| PR title prefix and wait labels | tehas `pr_title.rs`, millwright `factory titles`, `STUCK`, `HALT`, `needs-human-attention`, `tehas:awaiting-merge` | industry writes the title from `tehas status` and GitHub. Labels: `tehas:awaiting-merge` (mergeable) and `needs-human-attention` (a person decides), nothing else |
| Order of the queue | tehas `tehas:next`, `tehas:urgent`, lowest number first; foreman `scripts/queue` | industry orders and readies one at a time. tehas starts what is ready, oldest label first |
| Drain and undrain | person, upgrade | the same. An upgrade's own drain is cleared by the upgrade (#391) |

## Deletions

### tehas

- `console/dispatch/src/decide.rs`: `fixer_ok`, `fixer_grant`,
  `fixer_refused`, `feed_ok`, `epic_part`, `epic_ready`, the millwright arm
  of `park_holds`, `MILLWRIGHT_HELD`, and the open-pull-request skip at the
  `tehas:ready` check (it becomes "already in review, nothing to start").
- `console/dispatch/src/settings.rs` and `core/src/settings/rules.rs`:
  `TEHAS_MILLWRIGHT_FEED`, `_MAX_FEEDS`, `_EPICS`, `_MAX_RETRIES`,
  `_MAX_PLAN_ANSWERS`, `TEHAS_MAX_AWAITING`, `TEHAS_REFRESH_EVERY`,
  `TEHAS_REFRESH_SLOTS`, `TEHAS_REFRESH_MAX`. `TEHAS_MILLWRIGHT_LOGIN`
  stays as a name for records. It may now also be in
  `TEHAS_ALLOWED_LABELERS`, and a login there may end in `[bot]`.
- `console/dispatch/src/refresh.rs`, the refresh lane in `decide.rs`, the
  scheduling half of `retry.rs` (`refresh_why`, `refresh_ok`), the refresh
  timer. Kept: the refresh cycle itself, behind a new verb.
- `console/src/pr_title.rs` and its poll and cycle-end calls. The
  `pr-title` feature goes from `tehas api`.
- The `tehas:refreshing`, `tehas:millwright-escalated` and `STUCK`
  labels, from `tehas labels` and the store.

### tehas-industry

- The skill's "Stop feeding when the line waits on merges", "Grant mode",
  the stale-once and conflict takeover paths, `factory titles`, `factory
  stuck` as a separate verb, and `factory merges` as a gate (kept as rows
  of the report).
- `crates/millwright/src/merge.rs` as a gate, `stale.rs` takeover marks,
  `pulls.rs` Keeper split (industry is the only writer).
- The eight sibling skills fold into three: the pass, shaping (with
  brainstorm and diagnose), and the slow jobs (improve, triage, audit,
  disk, release). The adapter's README loses what moved to Rust.
- `MW_GRANT` and `MW_FEED`: one mode. The foreman stops hardcoding the
  grant.

### Added in industry

- The loop's allowance counts the factory's pull requests that wait for
  review against a per-factory `wip` in `factory.toml`. That is the one
  WIP rule.
- The loop calls `tehas refresh <issue>` for each conflicting factory pull
  request, at most one a factory at a time. A refresh that parks goes to
  the millwright as an event.
- `industry titles`: one writer of the title prefix, from `tehas status`
  (running) and GitHub (mergeable, a person's label).
- `crates/queue` holds what the millwright may ready: an issue a person
  wrote or approved through an epic, the millwright's reshape of one, a
  retry after a park with a changed body, at most N cycles an issue. The
  skill calls it and does not restate it.

## Releases

Each pair goes into the end-to-end manifest together, and both are adopted
with one settings change.

| Pair | tehas | industry | Contents |
|---|---|---|---|
| 1 | v0.24.6 | v0.8.8 | tehas#1482 reposition ends clean; #391 upgrade undrain; tehas-settings#39; all factories to v0.24.6 with pi-rukas v0.14.48 or later |
| 2 | v0.25.0 | v0.9.0 | The millwright is an allowed labeller; tehas deletes grant, feed, epics and retry logic; industry's queue policy and one mode in the foreman |
| 3 | v0.26.0 | v0.10.0 | WIP in the allowance; `tehas refresh` verb, tehas drops refresh scheduling and `TEHAS_MAX_AWAITING`; industry schedules refreshes and writes titles; `pr_title.rs` goes |
| 4 | none | v0.11.0 | Skill fold: three skills, deleted rules, adapter cut to what Rust does not hold |

Pair 2 must be adopted in one step. A tehas v0.25.0 factory with an
industry v0.8 millwright has no feed, and the reverse has a millwright
that readies without the grant's checks. `industry settings check`
refuses the mixed pair.

## Production fluency in tehas, in parallel

These make a cycle end green more often. They stay in the factory.

- pi-rukas: the reposition gate accepts a tree whose diff matches the
  tip. An adversarial bound kill retries once at double the bound.
- `intent-park` on `contradicted-by-code` and
  `unresolved-critical-open-point` goes to one automatic refine
  (`store/src/park.rs` refine set). The planner writes a point it proposed
  an answer for as resolved.
- CI runs `verify.sh --full` (format and clippy), so `tehas setup` cannot
  fail on main again (#1468, #1473).
