# Change feed: one watcher per industry, then webhooks

**Goal:** a factory polls GitHub in full only when its repository changed.
Industry watches every factory's repository with one cheap request each and
wakes the factory that changed. In a release after 2.0 GitHub webhooks feed the same wake.
The factory's own timer stays as the fallback, and its interval is a setting.

**Status:** phase 1 is in progress in tehas. Phases 2 and 3 are planned for
a release after industry 2.0 (retargeted from v1.1.0 at 2.0's clean house,
2026-11-24); the owner picks which.

## Why

Every factory runs a full dispatcher poll every two minutes, changed or not.
A poll is several GraphQL calls (the queue's page, comments in chunks of ten
issues, pull requests). The factories of one organisation share one
installation of the industry's GitHub App, so they share its limits.

On 2026-11-17 the three factories on tehas-app repositories were refused
with "rate limit" at the same minutes, about twelve polls an hour all day,
and every poll from 14:04 to 14:18. Factories of other organisations were
not refused. The installation's hourly GraphQL budget was 10% spent
(494 of 5000). So the refusals are GitHub's short-window limits on the
shared installation (points a minute, requests at once), hit when polls of
several factories overlap.

While a factory's polls fail it sees no queue and starts nothing. Industry
then reads it as stale and lets its limit lapse to zero, so one failed
stretch costs more than its own minutes.

Most polls find nothing new. Waking a factory only when its repository
changed removes most of the load and spreads out what is left.

## Phase 1: the poll interval is a setting (tehas)

- `TEHAS_POLL_SECS`, whole seconds, 30 to 3600, default 120: today's
  behaviour for anyone who does not set it. `tehas setup` and `tehas update`
  write a drop-in for `tehas-dispatch.timer` when it differs from the
  default and remove it when it does not.
- `tehas dispatch --soon` asks for a poll now and returns at once. It
  creates `state/dispatch.again`, which `tehas-dispatch.path` already turns
  into a start of the dispatch service. A poll already running is followed
  by one more. This is the wake that phases 2 and 3 use.

Nothing in industry changes in this phase. The factories keep the default.

## Phase 2: the change watcher (industry, after 2.0, #1402)

**The request.** For each factory's repository, one REST request:
`GET /repos/{owner}/{repo}/issues?state=all&sort=updated&direction=desc&per_page=1`
with `If-None-Match` set to the last answer's `ETag`. Pull requests are
issues to this endpoint, so a label, a comment, a push to a pull request or
a new issue all move its first item's `updated_at`. GitHub answers 304 when
nothing changed, and a 304 to an authorised conditional request does not
count against the rate limit. The URL stays fixed so the ETag stays valid.
A check run finishing does not move `updated_at`, so a CI result alone is
not seen: the factory's fallback timer catches it, and phase 3's
`check_suite` events see it at once.

**The cadence.** Each repository every 60 seconds by default, spread over the
minute, not all at once. One request a repository a minute, mostly free.

**The wake.** A changed answer wakes that factory through the factory API:
a new `wake` ask (tehas-app/tehas#2436) that runs `tehas dispatch --soon` as the factory's user
(AGENTS.md rule 1: commands, never files). Industry spaces the wakes of
factories that share an installation, at least 15 seconds apart, so their
polls do not overlap. A held or drained factory is not woken.

**The fallback.** With the watcher on, industry's factories run with a long
`TEHAS_POLL_SECS` (1800 suggested) in their `instance.env`, so a change the
watcher missed is still seen. `industry settings check` warns when the
watcher is on and a factory's interval is still the default, and when the
watcher is off and a factory's interval is long.

**The settings.** In the industry's settings:

```toml
[changes]
source = "timer"    # "timer" (today), "watch" or "webhook"
watch_secs = 60     # how often "watch" asks each repository
```

`timer` is the default, so an upgrade changes nothing until a person turns
it on. A malformed value stops the loop's start (rule 2).

**What it shows.** `industry status` gives each factory's last change seen,
last wake and the watcher's refusals. A refused or failed watch request is
logged with GitHub's status and error type, never the body.

**Tests.** The ETag round trip (200 then 304), a changed answer that wakes
exactly one factory, two wakes on one installation spaced out, a held
factory not woken, a refused request backing off, and the setting refused
when malformed. The decision of whom to wake is a pure function with its
own tests (rule 4).

**The factory API.** `wake` is a new item of `factory-api` and of tehas's
API document. The end-to-end repository drives `factory-api` at a release tag, so its
manifest is updated in its own pull request once both releases are out.

## Phase 3: webhooks (industry, after 2.0, #1403)

**The receiver.** An HTTPS route in industry takes the GitHub App's webhook.
Each delivery is checked against the app's webhook secret
(`X-Hub-Signature-256`, HMAC-SHA256, compared in constant time) before
anything is read. A delivery that fails the check is dropped and counted.
The secret is a systemd credential like the app key, never a setting or a
file in a repository.

**The events.** `issues`, `issue_comment`, `pull_request`,
`pull_request_review`, `check_suite` and `check_run`. A delivery names its
repository, which maps to the factory. The wake is phase 2's, spaced the
same way. Deliveries for a repository no factory serves are dropped.

**Lost deliveries.** GitHub does not retry failed deliveries on its own. With
`source = "webhook"` the watcher keeps running at a slow cadence
(`watch_secs = 600` suggested) and each factory keeps its fallback timer.

**The app.** The app's webhook is turned on with the receiver's URL and the
events above. The tehas App spec turns it off today; that changes for apps
that industry creates, and only when `source = "webhook"`.

**Open point for the owner: the public address.** The industry's host is
reachable on its private network only, and GitHub must reach the receiver over HTTPS. The choices
are a public port on the host, a tunnel (such as Cloudflare Tunnel), or a
hosted relay. Phase 3 does not start until this is decided.

## Order and releases

1. tehas: phase 1, in a tehas release. Factories keep the default.
2. industry after 2.0: phase 2, and the factory API's `wake`. Turned on for
   the host in its settings repository, with the factories' `TEHAS_POLL_SECS` set to the
   fallback in the same pull request.
3. industry after 2.0: phase 3 once the address is decided.

Each phase is reversible by its setting: `source = "timer"` and the
factories' default interval bring back today's polling.
