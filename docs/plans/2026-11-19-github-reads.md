# GitHub reads after 2.0: from polling to a push

**Goal:** industry reads GitHub only when something changed, and only the part
that changed. The destination is GitHub's webhooks, or an equivalent push.
Today's polling is the stopgap. Each step before the push builds a part the
push reuses: the change cursor, the per-issue cache and the path that wakes
one reader for one issue. Nothing is thrown away.

**Status:** phase 0 is released in v0.37.6. The rest is planned for a
release after industry 2.0 (retargeted from v1.1.0 at 2.0's clean house,
2026-11-24, and the file renamed from `2026-11-19-github-reads-v1.1.0.md`).
Nothing here is decided until the owner says so: see "Open questions".

**Builds on:** `docs/plans/2026-11-17-change-feed.md` (#1404, open), which
plans one watcher per industry that wakes a factory, then webhooks. That plan
is about the factories' own polls. This one is about industry's own reads,
and it orders the two together: see "How this orders #1404".

## Why

One GitHub App installation serves the workshop, industry's loop and the
factories of one owner, and they share its 5,000 GraphQL points an hour.
GitHub's own figures (`rateLimit(dryRun: true) { cost }`) showed where they
went before v0.37.6, on the busiest installation:

| Reader | Points an hour | What it is |
| --- | --- | --- |
| The queue sync's full issue read | about 3,960 (64%) | `Gh::issues`, `ISSUES_QUERY` in `crates/workshop/src/github.rs`. Run every 120 seconds, on every batch of factory events (read every 30 seconds) and on each press. The largest repository, about 370 issues, is 8 pages at 6 points. Half of each page was the closing pull requests' labels |
| The review read | about 1,000 (16%) | `crates/industry/src/reviews.rs`, every 120 seconds a factory, 8 points a read |
| The fields pass | about 600 | |
| The milestones pass's epics | about 430 | |

That was about 6,200 points an hour against 5,000, so the budget ran out about
48 minutes into each hour. While it is out, the queue, the review count and
the factories' own polls all fail.

Almost every one of those reads finds nothing new. The fix is to ask first
whether anything changed, and then to read only what did.

## Phase 0: done in v0.37.6

#1446, #1447 and #1448:

- a per-caller meter in `crates/github-client/src/meter.rs`: the
  `github budget:` lines, each window's points by caller, with GitHub's own
  count and what others spent;
- a floor of 120 seconds between syncs that no person asked for
  (`queue::budget::SYNC_FLOOR_SECS`);
- issue pages at half the price, the closing pull requests' labels asked
  apart;
- a review read of 25 a page;
- a short in-memory read cache with write invalidation, and REST lists asked
  with ETags (`crates/github-client/src/cache.rs`).

Estimated after: 2,000 to 2,500 points an hour. Not yet measured.

## Phase 1: measure

**What it builds.** No code. A day of `github budget:` lines from the
workshop and from industry's loop, after v0.37.6 is deployed.

**What to read.**
- Each process's `this process spent N points` per window, and its `top:`
  callers.
- `by others` in each line. Each process counts only itself, so the
  factories' share is GitHub's `used` less what the workshop and the loop
  spent in the same window. That is the factories' own polls, which this
  repository does not control. The tehas plan for its polls covers them.
- `hits` against `calls`: how often the cache and the ETags already answer.

**What it decides.** Whether the estimate holds, which reader is the largest
now, and how large the factories' share is. If industry's own share is under
1,000 an hour and the factories' share is the larger, phase 2's wake (the
#1404 watcher) moves ahead of phase 3.

**Points an hour:** no change.

## Phase 2: a free change check

**What it builds.** One REST conditional request per repository, asked by
industry's loop:

`GET /repos/{owner}/{repo}/issues?state=all&sort=updated&direction=desc&per_page=1`

with `If-None-Match` set to the last answer's `ETag`. This is #1404's
request. Pull requests are issues to this endpoint, so a label, a comment, a
new issue or a push to a pull request moves its first item's `updated_at`.
GitHub answers 304 when nothing changed, and a 304 to an authorised
conditional request is not counted. A 200 costs one REST request, from the
REST budget, never GraphQL points. The URL stays fixed so the ETag stays
valid.

Each answer becomes a change record per repository: a sequence number that
moves on each 200 whose first item changed, the `updated_at` it saw, and when
it was last asked. This record is the cursor that phases 3 to 5 reuse.

The loop puts the record in `industry status --json`, as an added field. The
workshop already reads that object every 30 seconds, so the record reaches
its readers with no new channel and no second request. One check per
repository, shared by every reader.

**What uses it now.** Before each timer-driven read, the reader compares the
repository's sequence number with the one it last read under. Equal means
skip.
- The queue sync on its timer and on a batch of factory events.
- The review read in `crates/industry/src/reviews.rs`.
- The milestones pass and the fields pass.

A person's press still reads at once, as today. A reader also reads when its
last read is older than a ceiling (10 minutes suggested), so a change the
check cannot see is still found: a check run finishing does not move
`updated_at`, and neither does a label renamed. A failed or refused check
counts as changed: a reader never skips on a check it could not make
(AGENTS.md rule 2, fail closed).

**Cadence.** Each repository every 60 seconds, spread over the minute.
GitHub's answer carries `Cache-Control: max-age=60`, so asking more often
gains nothing.

**Settings.** #1404's `[changes]` section. `source = "watch"` turns the
check on for industry's readers as well as for the factory wake. With
`source = "timer"`, the default, nothing changes on upgrade.

**Which later phase reuses it.** Phase 3 reads from the cursor it moves. In
phase 5 a webhook delivery moves the same sequence number, and the check
stays as the slow safety net.

**Points an hour:** estimated 1,000 to 1,500. Idle repositories cost nothing
on the timer; a busy factory still pays one full read for each minute it
changed.

**Tests.**
- The ETag round trip: 200, then 304, then 200 with a new first item moves
  the sequence once.
- A 304 is counted as a hit and no points.
- Whether a reader skips is a pure function (AGENTS.md rule 4) of the
  sequence it last read under, the current record, its last read's age, the
  ceiling and whether a person asked. Cases: equal skips, moved reads, a
  press reads, past the ceiling reads, a failed check reads.
- `industry status --json` carries the record, and an older loop's answer
  without it means "read as today".
- A malformed `[changes]` value stops the loop's start.

**How to know it worked.** A `rest` line appears for the check, with calls
near 60 an hour a repository and hits near calls when nothing moves. In the
`graphql` lines the queue sync, the review read and the passes fall in
`top:`, and `this process spent` falls toward 1,000 to 1,500.

## Phase 3: an incremental read

**What it builds.** A per-factory issue cache in the workshop: each issue's
fields as the queue reads them, its `updatedAt`, and the cursor it was read
up to.

- When phase 2's record moves, the workshop asks REST which issues changed:
  `GET /repos/{owner}/{repo}/issues?state=all&since=<cursor>&sort=updated`,
  paged. That is REST, not GraphQL. It then reads only those issues, by
  number, in one aliased GraphQL query in the half-price shape.
- **Closed.** `state=all` returns a closed issue as changed, and the cache
  takes its new state.
- **Transferred or deleted.** Neither shows in the list. A cached open issue
  that a read by number answers as missing, or as in another repository,
  leaves the cache. The full read below catches any that no read asked for.
- **A full read to check.** Once an hour, and at the workshop's start, the
  full `ISSUES_QUERY` read runs and is compared with the cache. A difference
  is logged as a count, with no issue text, and the full read wins.
- The cursor moves to the newest `updated_at` the read saw, less a margin of
  a few seconds, so an issue updated in the same second is not missed.

**Which later phase reuses it.** Phase 4 reads pull requests the same way.
In phase 5 a delivery names the issue, which goes straight to the read by
number. The cache, the cursor and the read by number stay as they are.

**Points an hour:** estimated 300 to 600. A change usually touches one to
three issues, about one point, against a full read of about 24 points for the
largest repository. The hourly check read is about 24 points a factory.

**Tests.**
- Which issues to read and how the cache changes is pure: given the cache,
  the cursor and the list of changed numbers with their times, the numbers to
  read and the new cursor.
- A closed issue updates, a transferred one and a deleted one leave, an
  issue updated in the cursor's own second is read.
- The hourly full read: equal to the cache logs nothing, a difference logs a
  count and replaces the cache.
- A failed incremental read falls back to the full read, never to the cache.

**How to know it worked.** `ISSUES_QUERY` calls in `top:` fall to about one
an hour a factory. A new caller, the read by number, shows small points per
call. The check read's difference count stays at 0 over a day.

## Phase 4: the review read from the same feed

**What it builds.** The review read in `crates/industry/src/reviews.rs`
reads only the pull requests whose `updated_at` moved since its cursor,
found by the same REST `since` list, and keeps the rest of its last answer.
The pure `count` does not change. A pull request's mergeable state and its
checks do not move `updated_at`, so the review read keeps a full read on a
slower timer (10 minutes suggested) until phase 5's `check_suite` events
replace it.

**Which later phase reuses it.** Phase 5's `pull_request` and
`pull_request_review` deliveries name the pull request and go to this read.

**Points an hour:** estimated 200 to 400 for industry in all, from about
1,000 for the review read alone before v0.37.6.

**Tests.** The pull requests to read again, given the cached answer and the
changed list, as a pure function. A pull request that left the open list
leaves the count. The slow full read replaces the cache.

**How to know it worked.** The review read's points in `top:` fall to a few
points a factory an hour, and its count on the landing page matches a full
read's at each slow timer.

## Phase 5: webhooks

**What it builds.** The App's webhook goes to a small public receiver that
relays into the private network. This replaces #1404's receiver route in
industry: industry stays on its private network.

- **Verified first.** Each delivery is checked against the App's webhook
  secret (`X-Hub-Signature-256`, HMAC-SHA256, compared in constant time)
  before anything is read. A delivery that fails is dropped and counted. The
  secret is a credential of the receiver, never a setting or a file in a
  repository.
- **Relays only what is needed.** The receiver keeps the event name, the
  action, the repository, the issue or pull request number and the delivery
  id. No body, no comment text, no title, no login, no secret goes further.
- **Pulled, not pushed.** Industry's loop fetches the relayed records over an
  outbound, authenticated connection. Nothing in the private network takes an
  inbound connection. The link has its own token, a credential like the App
  key.
- **Wakes exactly one reader for one issue.** `issues` and `issue_comment`
  move the repository's change record and hand the number to phase 3's read
  by number. `pull_request` and `pull_request_review` go to phase 4.
  `milestone` goes to the milestones pass. A factory's wake is #1404's,
  spaced the same way. A repository no factory serves is dropped.
- **Polling stays as a slow safety net.** With `source = "webhook"` the
  phase 2 check runs every 15 to 30 minutes and the readers' ceiling grows to
  match. The hourly full read of phase 3 stays.

**Points an hour:** estimated under 300 for industry, and close to the
number of real changes.

**Tests.**
- The signature check: a good one passes, a bad one, a missing one and one
  over a changed body are dropped. The comparison runs in constant time.
- What the receiver relays from a sample delivery of each event holds only
  the five fields above.
- Which reader and which issue a record wakes is a pure function, with a case
  per event and a dropped unknown repository.
- A gap in the relay brings the check back to its phase 2 cadence (see the
  third open question).

**How to know it worked.** The `rest` line's check calls fall to a few an
hour a repository. The `graphql` lines show reads by number tracking the
day's activity, and idle hours near 0. A new log line counts deliveries
received, relayed and dropped.

### Open questions for the owner

1. **Where the public receiver lives.** Choices: a public port on the
   industry's host, a tunnel to the host, or a small receiver on a public
   machine or hosted function, apart from the factories. Recommended: the
   small receiver apart from the host, with industry pulling from it. The
   host then opens no port, and the receiver holds no factory credential, only
   the webhook secret and the link's token.
2. **Which events.** Recommended to start with `issues`, `issue_comment`,
   `pull_request`, `pull_request_review` and `milestone`. Add `check_suite`
   when phase 4's slow timer shows it is worth it, as it is the noisiest.
   Leave out everything else.
3. **What happens if it goes down.** GitHub does not retry a failed delivery
   on its own. Recommended: industry notes how long since the receiver last
   answered. Past two minutes it brings the phase 2 check back to every 60
   seconds and says so in `industry status`. When the receiver is back, the
   check moves the cursor and phase 3 reads what changed, so nothing is lost.
   Asking GitHub to redeliver failed deliveries from the App's delivery list
   is possible, but not needed with the check in place.

## How this orders #1404

- #1404's phase 1 (tehas: `TEHAS_POLL_SECS` and `tehas dispatch --soon`) is
  in tehas's main branch. Nothing here repeats it.
- #1404's phase 2 (#1402, the watcher and the factory wake) is the same
  request as phase 2 here. Build the check first for industry's own readers,
  where it saves the most and needs no factory API change. Then add the wake,
  once tehas ships the factory API's `wake` ask (tehas#2436, in tehas's 1.1
  milestone), with the same record as its signal. If phase 1's figures show
  the factories' share is the larger, the wake comes first.
- #1404's phase 3 (#1403, webhooks) becomes phase 5 here, changed in two
  ways: a public receiver that relays into the private network instead of a
  route in industry, and deliveries that wake one reader for one issue, not
  only a factory.
- #1402 and #1403 sit in the 0.40 milestone today. The owner's word put
  this work in v1.1.0, which is after 2.0 now; the owner moves them.

## Order of pull requests

Each one small, each one independent of the ones after it, each one off by
its setting until turned on.

1. `github-client`: the conditional check and its change record, with the
   pure comparison. No caller yet.
2. Industry's loop runs the check per repository under `[changes]`, and puts
   the record in `industry status --json` and `wire::status`.
3. The review read skips on an unchanged record.
4. The workshop's queue sync, milestones pass and fields pass skip on an
   unchanged record.
5. The factory wake (#1402), after tehas#2436 is released.
6. The workshop's issue cache with the REST `since` list and the read by
   number, the hourly full read to check.
7. The review read from the same list.
8. The receiver, as its own small program, with the signature check and the
   relay. Then industry's loop pulls from it (#1403).

## Out of scope

- The factories' own polls. That is tehas's plan for its polls, in the tehas
  repository, and the factory API's `wake` ask.
- The search budget and the REST budget, beyond counting the check.
- GitHub Projects, which industry does not read.
- Any change to the release rules, the queue's ranking or what a page shows.
- A second App, a user token or a token per factory.
