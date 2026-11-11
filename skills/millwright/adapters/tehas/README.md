# The tehas adapter

For a factory that runs tehas (a single-project appliance: GitHub issues in,
pull requests out, cycles run by pi-rukas in a container). Read with
`SKILL.md`. Causes of stops seen so far: `parks.md`.

## Topic files

The rest of the tehas half is in files of their own, read when the work needs them:

- `writing-issues.md`: what a cycle reads from an issue, how to write one it can finish, and resume notes.
- `planning.md`: planning a split or a new issue with `tehas:plan`, and the improvement loop's proposals.
- `causes.md`: telling the causes of a stop apart (with `parks.md`, the caps seen).
- `releases.md`: the eras by image, and tagging and deploying a release.
- `triage.md`: where each verdict of the backlog's triage goes, and stuck pull requests.
- `audits.md`: what to audit when the line has nothing to do, and where the lens texts are.

Where a tehas host's disk goes is in `../../../millwright-disk/cruft/adapter-tehas.md`.

## Settings

Beside the common ones (`SKILL.md`, Setup). In the factory's
`millwright.env` in the industry's settings repository:

```
MW_ADAPTER=tehas
MW_BACKLOG=<owner>/<backlog>   # private; where findings go
MW_FACTORY_LOGIN=<login>       # who the factory opens pull requests as
MW_COMPONENTS="tehas=<owner>/tehas pi-rukas=<owner>/pi-rukas host=-"
```

In the local `~/.config/millwright/<factory>.env`, since they belong to the
machine the millwright runs on:

```
MW_SSH_HOST=tehas-tehas        # the factory host
MW_SSH_USER=boss               # the factory's user
MW_SSH_KEY=~/.ssh/<key>        # optional
```

List every part a finding can be about: the factory's repository, the agent
(pi-rukas), the industry and its settings, and `host=-` for the machines.

The scripts run only the factory's own commands as its user, plus reads of
its logs where the API has no answer yet (marked GAP in the adapter's code,
`crates/millwright/src/factory`).
`factory status --sweep` reads `tehas status --json` and, from GitHub as
`gh` is logged in, when `needs-human-attention` last went on each open issue that carries it. Its
`queued` is what the dispatcher could start: ready issues not running or
stopped, less those its last poll held with `skip` or `wait` (an open
planning session, an open blocker). `waiting` is tehas's own demand figure,
which counts those too.
A stop whose newest work run was a start the factory refused before any
step (`tehas history --json`) carries the word `refused`; a history it cannot
read leaves the stop without it. See parks.md's "refused start" row.
Its `free` is the status's `room`, the room the last poll saw before its own
starts: after a poll that started cycles it still counts the places they
took, until the next poll (2026-10-29, 7 starts, `free 7` with all 7 busy).
Read the dispatcher's `holding:` line when the two disagree.

Industry reports a factory stuck from `waiting`, `room` and the newest
start, since `tehas status --json` says neither which issues the dispatcher
holds nor why. Its stuck report therefore carries no blocker list from a
tehas release that does not add one: `factory decisions` is where the `wait`,
`skip` and `hold` lines are, each with its issue and reason.

The sweep ends with three `merges` lines from the same read as `factory
merges`: `merges waiting <n>`, `merges merged <n>` and `merges left <n>`.
They are an addition, not one of the shared lines every adapter must answer:
where `MW_FACTORY_LOGIN` is unset, or the read fails, the sweep prints no `merges` line at all rather than a zero a
pass could mistake for a free line. A pass that must decide reads
`factory merges`, which fails its verb instead of saying nothing. The rule
that uses them is SKILL.md's "Stop feeding when the line waits on merges";
`waiting` there compares against `queued` above, which is this adapter's
startable count, and over MCP against `inLine` (see the MCP note: check what
is in line before taking it). `queued 0` is not a blocked line: there is no
queue to clear, so the waits on merges give no reason to hold, and `industry
status` says so by naming no `merges` reason for it.

`factory overlap` reads the body's `[paths: ...]` lists when it has one, and
every backticked path, Out of scope included, when it has none. A directory
matches everything under it: read the hits against the deliverables' paths. A
mention does not block a ready; a real shared file does. It compares against
issues already ready, so ready them in order and overlap the next one.

The workshop's queue holds by the same reading on every sync: an issue whose
paths meet a running or planned issue's, or one it put first, gets no
`tehas:next`, and the chat says why. That is industry's overlap hold. It
orders and does not gate: until the factory starts only what industry marks,
a held issue can still start without `tehas:next`, so keep the factory's
`TEHAS_OVERLAP_HOLD` on.

Every verb runs `industry-millwright factory`, which holds the adapter;
`scripts/factory` loads the settings and hands over. An industry release
installs it; in a session of your own, `cargo install --path crates/millwright`
from tehas-industry puts it on PATH. It reads GitHub as `gh` is logged in.

### Over MCP

With `MW_REACH=mcp` in the local file the adapter reads the factory's
read-only MCP server (tehas `host/docs/mcp-server.md`, on with `TEHAS_MCP=1`)
through `industry-mcp`, and needs no SSH settings:

```
MW_REACH=mcp
MW_MCP_URL=https://<factory host>/mcp   # the factory's MCP URL
MW_MCP_KEY_FILE=~/.config/millwright/<factory>.mcp-key   # mode 600
MW_FOLLOW_EVERY=15   # optional: seconds between follow's polls, at least 1
```

The key file's name says which factory it is for: `<factory>.mcp-key`, or
`INDUSTRY_MCP_KEY_<FACTORY>` as industry's secrets name it. A key file named
for another factory stops the verb with 78 before anything is sent, naming the
key file by its basename. A pair inherited from the environment, as the chat
exports for its own factory, is used only for that factory; for another, that
factory's own `INDUSTRY_MCP_KEY_` file beside it is used, and the URL must come
from its settings. `industry-mcp` names the URL and the key file's basename
when the server refuses a request.

| Verb | Over MCP |
| --- | --- |
| `status` | `factory_status` as short lines (health, its text, pause, limit, queue, a line a cycle and a planning session, demand, platform), at most 10 lines a list and 200 characters a line; when `/mcp` refuses, the health page after a `source` line, as below |
| `status --json` | `factory_status` whole, as JSON, for a field the lines leave out; over SSH, `tehas status --json` |
| `status --sweep` | `factory_status` for health, free, waiting and queued; the stops from GitHub, the same search as over SSH, not the factory's ticket lists; and `factory_sessions` for each stop's newest work run, for the word `refused` (`industry-mcp refused`). When `/mcp` refuses, the health page, as below, and the stops still from GitHub. With `MW_GATE`, the factory's hold note from `ssh $MW_GATE factory hold <project>` as a `held` line, asked first, so a factory a person stopped is held, not down |
| `history [issue]` | `factory_sessions`, filtered by `issue` for one issue, with the keys of `tehas history --json` where they differ (`pr`, `step`) |
| `follow` | `factory_events`, polled; exits 69 until tehas has the tool |
| `decisions [n]` | `factory_decisions` with `limit` n (15 unset, at most 200), as JSON; exits 69 on a tehas that does not serve it yet |
| `park-evidence` | `factory_park` for the issue, as JSON: the last stopped run's step, cap, cause and failing check lines. The disk, the run's branch and the kept worktree are not served: say so in the report. Exits 69 on a tehas that does not serve it yet |
| `eras` | exits 69 until `factory_sessions` carries the agent image |
| `chain` | unchanged: it reads only GitHub |
| `disk`, `clean` | through industry's gate, `ssh $MW_GATE factory disk\|clean <project>`, with no tool on the server; exit 69 without `MW_GATE` |
| `overlap` | unchanged: `industry-millwright` reads only GitHub |
| `takeover` | exits 69: in the chat, ask the factory to finish the cycle instead, as "Asking the factory to finish" says |
| `stuck` | unchanged: `industry-millwright` reads only GitHub |
| `stale` | unchanged: `industry-millwright` reads only GitHub |
| `merges` | unchanged: `industry-millwright` reads only GitHub, so it answers in the chat where a factory file read would exit 69 |
| `titles` | reads `tehas api` through industry's gate, `ssh $MW_GATE factory api <project>`, with no tool on the server; without an answer, or with one of another repository, it writes no title, exit 3. While a pull request that changes the title rule is open, read and write no title |

The server does not say how many slots are free. The sweep's `free` is 0
while the factory is paused, stale or without a usable limit, or while a
cycle is building and an issue is in line (the line may be waiting for that
slot), and 1 otherwise: a slot may be free, and one is all that is known.
With nothing building, a slot is free whatever is in line. The sweep's
`queued` over MCP is tehas's `inLine`, which counts the issues the dispatcher
holds too (an open blocker, an open planning session), so it is not the SSH
path's startable count: check what is in line before taking `queued` as
work that can start. `stopped` is
the time the issue was last updated, not the time the stop label went on.
When a verb exits 69, say in the report what was not read and why.

A refused read is its own case. When `/mcp` answers 401, 403 or 405, or 502
from the proxy in front of it, `industry-mcp` exits 77, not 1. `status` and
`status --sweep` then read the factory's health page, `GET /health` on the
same origin, asked with no key, and print from it after a first line
`source health-page (mcp refused: <status>)`. The page has the health, the
queue, the cycles, the demand, the limit and the pause, so the sweep's
`health`, `free`, `waiting` and `queued` lines are there; the `stopped`
lines come from GitHub either way. They exit 77 only when the page does
not answer either. A 401 or 502 from `/mcp` while `/health` answers 200 is a
broken read path, not a factory that is down: read `/health` and GitHub, and
say in the report what was not read.

`disk` sends `disk-probe.sh`, and `clean` runs `tehasbot clean`, as the
factory's user. Neither is in the factory API yet: both are marked GAP in
the adapter's code, for tehas to take over with a verb of its own. The gate has no
way to run anything else on the machine.

#### Still read over SSH

With `MW_REACH=mcp`, these reads still go over SSH, each through industry's
gate (`ssh $MW_GATE factory <verb> <project>`), never as the factory's user:

| Read | Verb | Why it is not over MCP | What would move it |
| --- | --- | --- | --- |
| The hold note | `status --sweep` | It is industry's own record of a drain or stop, not the factory's: the factory API has nothing to serve | Nothing in tehas; it stays with industry |
| The disk | `status --sweep`, `disk` | The machine's file systems are not part of the factory API | A disk tool in tehas; none is filed |
| `tehas api` | `titles` | The server has no tool for the factory's features and title prefixes | A tool in tehas; none is filed |

`clean` goes through the gate too, but it changes the machine, so it stays off
the read-only server by design. Without `MW_GATE` nothing is read over SSH at
all: `disk` and `clean` exit 69, `titles` writes no title, and the sweep leaves
out its `held` and `disk` lines.

The SSH way in (`MW_REACH` unset) stays for a person's own session, where the
factory's user is the only account on hand. Its reads of the factory's files
are marked GAP in the adapter's code.

The key: `industry workshop create` points each factory's `MW_MCP_KEY_FILE` at
industry's secret `INDUSTRY_MCP_KEY_<FACTORY>`, the key `industry init`
makes for each factory in `[workshop]`, which `industry factory create` gives
the factory's server. A session of a person's own places
`<factory>.mcp-key` by hand. A missing URL, a missing or unreadable key file,
or one named for another factory stops the verb with 78 before any call.

### Grant mode

With `MW_GRANT=millwright` the millwright is its own login under tehas's
millwright grant (tehas `host/docs/operating.md`, "The millwright's grant").
Its `tehas:ready` starts a cycle only on an issue a person approved before,
title and body unchanged since, fewer than `TEHAS_MILLWRIGHT_MAX_RETRIES`
times since that approval; otherwise the label comes off and the issue says
why. Only a title or text an outsider changed after the label goes unsaid: the
factory skips the issue as it does a feed's, below. Before the label, comment
once, the comment starting with
`<!-- tehas:millwright issue=<n> action=retry -->` (or `action=change` with
guidance, below), within ten minutes of the label and not edited after:
that comment reaches the cycle, as `retry-context.md`, where the instance
gives cycles images or files (`TEHAS_WORK_IMAGES=1` or `TEHAS_WORK_FILES=1`);
elsewhere it reaches none. `tehas:millwright-escalated` says a person
decides. The order of the queue is `scripts/queue`'s, never a hand-set
`tehas:next`.

`MW_FEED=1` says the factory's `instance.env` sets `TEHAS_MILLWRIGHT_FEED=1`
(tehas v0.18.0 on, Rust dispatcher only). Then the millwright's `tehas:ready`
also starts the first cycle of an issue no person approved a cycle of, when:

- an account in `TEHAS_ALLOWED_LABELERS` wrote it, so never a ticket of the
  millwright's or the bot's;
- nobody outside that list changed its title or text since. The millwright
  is outside the list, so a reshaped issue goes to the owner with its link;
- it carries none of `tehas:improvement`, `cross-project`,
  `needs-human-attention` and `tehas:millwright-escalated`;
- no allowed labeller took `tehas:ready` off it before.

When the first, third or fourth fails, the label comes off and the issue says
why: do not apply it again, hand the issue to the owner.

When the second fails, nothing says so. The label stays, the issue gets no
comment, and the factory skips it on every poll. Its log line (`skip #<n>: its
text was changed by ...`) is out of reach over MCP, where `decisions` exits
69, and the queue still counts the issue as ready, so it can take `tehas:next`
and hold a place. So before a feed's ready, read the issue's last edit
(`lastEditedAt` and `editor` in GraphQL) and its `renamed` events (`gh api
"repos/$MW_REPO/issues/<n>/events" --paginate`). If an account outside the
list did either after the issue was written, do not ready it: hand it to the
owner with its link. A ready of yours can still sit: the same silence falls on
a change made after the label, and an edit can go unnoticed. If an issue with
your `tehas:ready` does not start with a slot free, the fed cycles under their
cap and no other limit of the dispatcher's in the way, take the label off and
hand the issue to the owner with its link.

Take the issues `scripts/queue` shows as `NeedsApproval`, in its order. `factory overlap` still runs before each
ready. Exit 1 is answered as ever, and the blocked marker is a comment, so it
leaves the body alone. On exit 3 compare by hand: a feed's body takes no
added paths. A feed's ready needs no marker comment. The other checks of any
start still apply: epics, the size limit, the slots.

At most `TEHAS_MILLWRIGHT_MAX_FEEDS` fed cycles run at once (2 unless
`instance.env` says otherwise; with `MW_SETTINGS_DIR` the file is there). Past
that the label stays and the issue waits, and so it does when tehas cannot
count them. A waiting issue is not startable work: leave its label, do not
count it, and ready no more of them until a fed cycle ends.

After a park the dispatcher holds a new `tehas:ready` while the issue
still has the body that cycle ran on, the millwright's too (`hold #<n>: its
last cycle parked on ...`, tehas `host/docs/operating.md`). Only a park by a
provider outage is exempt, and it has its own retry rule. So a requeue after
a stop takes one of three paths:

- **After a fed cycle**, however it ended: do not comment or label. It rests
  on no person's approval, so the grant cannot retry it. Hand the issue to
  the owner in the chat with its link, with the guidance or the body change
  you propose. A cycle was fed when no allowed labeller's `tehas:ready` is in
  the issue's timeline.
- **After a park**, any park but a provider outage: do not comment or label.
  Hand the issue to the owner in the chat with its link, with the guidance
  or the body change you propose, so they can edit the body or tick the
  park's `Retry from a clean start`, which is never held.
- **After any other stop**, guidance only, the same work run differently:
  write it as the `action=change` comment, which keeps the person's
  approval, then apply `tehas:ready`. The comment's first line is the
  marker alone, and the guidance follows on the next lines. A change to the
  body (scope, a fact, a deliverable, a rewrite or a split) ends the
  approval, so the grant cannot start it: make the change, then hand the
  issue to the owner the same way.

## A person's refine

`tehas:refine` from an account in `TEHAS_ALLOWED_LABELERS` asks for a
refining session: a planning session that files the request as one issue a
cycle can finish (tehas `host/docs/operating.md`, "Refining a request"). It
is always actionable (owner decision, 2026-11-01): the newest `tehas:ready`
or `tehas:refine` from an allowed account is the approval, and an edit to
the body since ends it, as for `tehas:ready`. While the label is on, the
session is asked for or running: the issue is busy, leave it alone.

A refine that failed or parked (a planning turn with exit 2, a handoff
with `needs-human-attention`) is the millwright's to pick up. The
millwright binary reads it as approved and offers only `person` and `ask`:
its `tehas:ready` would build the unrefined request, and under
`MW_GRANT=millwright` its `tehas:refine` starts nothing outside an epic
made ready. So what it may do on a refine is:

- read why the session stopped (the bot's last comments, `planning.md`);
- ask the owner one named question when a choice holds it (the request
  reads two ways, a part is the owner's to decide);
- hand it to the owner in the chat with its link and the one step to take:
  apply `tehas:refine` again (a planner failure, exit 40), change the
  request first (`draft-invalid`, a body the planner cannot ground), or
  change a people-only file (`triage.md`, "Where each verdict goes");
- once the session filed, read the filed issue and apply `tehas:ready` as
  for any filed part, within the grant.

Never leave a failed refine parked with no word: every pick-up ends in a
filed issue or a named ask.

## Epics made ready

An epic is an issue with open sub-issues. The dispatcher never starts one:
it takes the `tehas:ready` off, comments "Tehas took `tehas:ready` off this
issue and started nothing ... An epic is never started", and starts nothing
(tehas `host/docs/operating.md`). List the open ones it declined:

    gh api -X GET search/issues --jq '.items[].number' \
      -f q="repo:$MW_REPO is:issue is:open in:comments \"an epic is never started\""

The search also finds issues that quote the phrase. For each, read the
`tehas:ready` events (`gh api "repos/$MW_REPO/issues/<n>/timeline"
--paginate`): the epic was made ready when its last `labeled` event came
from an account in `TEHAS_ALLOWED_LABELERS` and the bot took the label off
after it. It is taken up when `mw-mem act` already holds an `epic` action on
it at or after that label. A ready from anyone else, the millwright's own
included, asks for nothing.

The parts are the sub-issues, in `factory chain` order. A part is planned
when its body is a cycle's issue (`writing-issues.md`: Deliverables with
paths, Acceptance criteria). One that is not is planned as `planning.md`
says: its body made the brief, then `tehas:plan`, and **Update this issue**
ticked when the draft is right, so the plan becomes the part's text and no
second issue is filed. Then the blocked marker naming the earlier open
parts, and `tehas:ready`.

Under `MW_GRANT=millwright` the epic's ready reaches no part yet (tehas#1461
proposes it). Until then the feed may ready a part an allowed account wrote
and nobody outside the list changed, as for any feed. A part the planner
filed or rewrote is the bot's text, so the feed will not take it, and a
`tehas:plan` from the millwright makes each turn ask a person. Those go to
the owner: one ask per epic, a row per part with its link and the label to
apply (`tehas:plan` or `tehas:ready`).

## Words

| SKILL.md says | tehas says |
| --- | --- |
| run | cycle |
| stop, park | handoff with a cap (`needs-human-attention`, often `tehas:question`) |
| approve, queue | the label `tehas:ready`, applied by an account in `TEHAS_ALLOWED_LABELERS`; `tehas:refine` from such an account approves too, for a refining session |
| in review | an open PR from `feature/issue-<n>-*` that closes the issue |
| owns the issue | `tehas:running` |
| block | `tehas:blocked` plus `<!-- tehas:blocked by=12,34 -->` in a comment |
| refresh | a cycle that rebases a conflicting cycle PR, in its own lane |
| stuck | a cycle PR with no cycle running whose issue carries `needs-human-attention` |

## Facts that drive everything

- **A cycle sees only the issue title and body.** Comments never reach it,
  save the millwright grant's marked comment (see "Grant mode").
- **The label approves the body as it is at labelling time.** Edit the body,
  then label. A person's `tehas:refine` approves the same way (see "A
  person's refine"). The dispatcher reads label events and checks who applied the
  label; a label that is already there makes no event. To re-approve, remove
  `tehas:ready` first, then add it.
- Test for a label with `any(.labels[].name; . == "tehas:running")`, never
  `index(...)` on the list: it answered "running" for an issue that was not,
  and a chain of edits then skipped the body but kept the relabel.
- `tehas:ready` from an allowed labeller starts a fresh cycle whatever other
  labels the issue carries.
- The dispatcher takes `tehas:urgent`, then refreshes, then `tehas:next`, then
  the lowest issue number.
- **Blocking:** the `by=` marker is read only from a **comment** by an allowed
  account. In the body it is ignored and the issue waits for good. The
  blocker numbers are issues; the issue starts when they close.
  When shaping or re-checking a blocked issue, put the marker in a comment,
  wrapped as `<!-- tehas:blocked by=12,34 -->`, and delete any copy in the body.
- **A requeue after a park needs a changed body.** The dispatcher holds it
  ("hold #n: its last cycle parked on <cap> and the body has not changed
  since"), even when the cause is gone. For a millwright whose label counts
  as an allowed labeller's, add a one-line resume note that names what
  changed (the fix that merged), then remove and add `tehas:ready`. Under
  `MW_GRANT=millwright` the edit ends the approval: make it, then hand the
  issue to the owner in the chat with its link (see "Grant mode").
- The blocked marker's numbers may be pull requests: the dispatcher reads
  each with `issueOrPullRequest`, and a merged one counts as closed. Block
  parked issues on the fix's pull request itself, and they start the poll
  after it merges (#727, #740).
- The dispatcher takes the lowest number first, so an epic's serial chain
  waits behind every older queued issue at each step. Give the chain's head
  (`factory chain <epic>`) `tehas:next` once its blockers close (#676).
- A cycle's pull request opens as a draft and is marked ready only when its
  review ends cleanly. When the review's fix step fails (`lens-fix-*`,
  `step-failed:lens-fix`), it stays a draft, though CI and the adversarial
  gate may be green (#748, #749, #753). Before tehas#821 the refresh never
  took a draft, so a draft that conflicted after other merges stayed
  conflicting (#759). A review lane that ends at its
  30-min bound with no verdict (`review-incomplete`) leaves it a draft too.
  Flag it to the owner: mark it ready, or rebase it. Where the factory's
  notes let the millwright mark such a draft ready itself, the caps in
  SKILL.md ("Feed the line") decide which drafts it may take.
- `tehas:question` hides an issue from refine and plan. A handoff applies it
  with `needs-human-attention`. Taking `tehas:question` off an issue in
  review is the owner's call (the auto mode refused it).
- The refresh takes a draft and a handed-off pull request alike since
  tehas#821 (fixes tehas#817, 2026-10-26), and its start takes
  `needs-human-attention` and `tehas:question` off the issue. It runs every
  hour, on the bot's pull requests whose issue carries `tehas:awaiting-merge`
  or `needs-human-attention` and no `tehas:running`, and only when the pull
  request is the one open pull request that closes the issue. The dispatcher
  then drops it for reasons GitHub mostly does not show: a refresh of it
  that parked (never retried on its own), its cap, a changed body, the
  setting off.
- So a conflict that stays untouched for `MW_STALE_HOURS` is one the refresh
  declined. `factory stale` marks it `takeover=yes` unless `tehas:refreshing`
  says a refresh is queued or another open pull request closes the issue
  (`also=`), and `millwright-brainstorm` resolves its conflicts on a new
  branch. Once that branch's pull request is open the refresh leaves the old
  one alone, and `factory stale` reads it `also=<new>`, `takeover=no`.
  `factory stale` reads the stopped
  (`needs-human-attention`) and questioned (`tehas:question`) issues with no
  open pull request, and the bot's pull requests from `feature/issue-<n>-*`;
  an issue with `tehas:running` is never stale.
- A question asked by an account whose comments are hidden is invisible to
  the dispatcher ("its question is not among the last 100 comments").
- A planning session open on an issue blocks cycles on it ("a planning
  session is open on it; end it first").
- `Closes #n` in a part a person wrote by hand may not have fired: GitHub
  closes only what a merged pull request's own text links. Before you count
  such a part done, check the issue's own state.

## Pull request titles

The rule is tehas's (tehas-app/tehas#1179). A title starts with one prefix or
none:

- `WIP: ` while the linked issue carries `tehas:running` or the pull request
  carries `tehas:refreshing`;
- `HALT: ` when no cycle runs and the linked issue carries
  `needs-human-attention`;
- no prefix otherwise. That is what ok to merge looks like, and a person
  clearing the label clears the prefix.

A pull request that would be `HALT: ` has no prefix when it is proven fine to
merge, though the label stays: GitHub calls it clean (no draft, mergeable,
merge state `clean`), and the last review the factory's login left on it (the
comment with the `pi-rukas:lens-residuals` marker) came at or after the head
commit and lists no finding above `MEDIUM`. A severity not known blocks, and
so does a full page of 100 comments, which may hide a later review. A read
that fails here is a `left` line and the title stays.

`HALT: ` was `STUCK: ` before; an old `STUCK: ` is taken off like the others.

It holds only for the factory's own pull requests: head `feature/issue-<n>-*`,
author `MW_FACTORY_LOGIN`, closing issue `<n>`. A person's is never touched.
A cycle's pull request that does not close the issue its branch names is a
`left` line: its state is not known, so its title stays.

Industry writes the prefixes on every factory it hosts. A factory whose
`tehas api` lists the feature `pr-title` writes them too, by the same rule and
the same proof, so the two agree; the factory's copy goes in a later tehas
release. When `tehas api` cannot be read, or is of another repository, the verb
writes nothing.

The verb writes through REST, `PATCH repos/<repo>/pulls/<n>`, not `gh pr edit`,
which asks a GraphQL question a bot's token may not answer (#120). It writes
as `gh` is logged in. In the chat that is the chat's App, whose "Pull requests:
read and write" allows it and which needs nothing more; the App's Contents
stay read. In a session of your own it is your account, and the title's
history shows it. The millwright's grant in tehas is about starts and does not
come into it.

The prefix follows the state only as often as the verb runs, once a pass. A
cycle that starts on a `HALT: ` pull request keeps that title until the next
pass, or the next poll of a factory with the feature. Read the state from
`factory stuck`, which goes by the labels and not by the title, and from
`factory merges`, which counts the same states for the queue and never looks
at a title either. A title with no prefix is not a pull request that is merged:
the merged list of the same read says that, and where GitHub gives no
`mergedAt` to read for one of them, `factory merges` counts it neither as a
merge nor as a row for the owner.

## Taking over a finished cycle

`factory takeover <issue>` is the step of `SKILL.md`'s "Unstick a stopped
run" for a change that is done with its failure outside it. It needs SSH
reach and `industry-millwright` on PATH, and runs from a checkout of
`MW_REPO`, which it does not disturb. It marks a GAP: the API has no way to
get this work out, so it reads the kept workspace. Where the factory lists
the feature `finish`, the ask in "Asking the factory to finish" has the
factory open the pull request instead, with no SSH; that is the chat's path.

This path is for a cycle with no pull request. When the issue already has an
open one, including the draft `review-incomplete` leaves, it does not apply
and `SKILL.md`'s "Feed the line" decides. The verb reads no GitHub: it goes by
the newest run's `pr` in `tehas history`, and with one it exits 5, names it
and adds `Replaces <url>` to the text.

It refuses, exit 3, while `tehas status` lists the issue as running, or when
the status cannot say, as on a stale file: `tehas history` lists only what
has ended, so a retry's live workspace would pass for the kept one.

It looks in `~/tehas/work/<repo>-<n>`, then in the `.before-retry` copy. It
takes the commits of `feature/issue-<n>-*` over the default branch and, when
there is no commit, what the inner worktree holds, new files too, read
against where that worktree's HEAD meets the branch or the default branch,
with a scratch index and object store so the workspace does not change. The
worktree's work gets a commit of its own. When that work was never committed
the output says so plainly; when the worktree holds commits it says they are
work left in the inner worktree, which no gate has seen. Anything else it
found is listed as left out. Work from the `.before-retry` copy is an earlier
attempt: the newest run's cap, failing lines and lanes do not speak for it,
so the verdict is not shown, exit 5, and the text says so. Work already on
the default branch exits 3 with nothing kept. The work goes on `takeover/issue-<n>`, off the freshly fetched default
branch, in `<repo>-takeover-<n>` beside the checkout, with no upstream so a
bare push goes nowhere. It runs the failing test files on the change and,
when they pass and the change does not touch them, on the default branch,
then `scripts/verify.sh --changed`, each with an empty `HOME` and none of
the session's environment. A stop after the patch applied, other than a check
that fails, removes the worktree and the branch again.

`review-incomplete` has no marker for a lane that ran out of time or disk:
it reads `ENOSPC`, `timed out` and `inactivity` in the run's `.err` log and
status files, and `ENOSPC` in its log. The first such line is in the
verdict. Read it before you trust it.

The pull request's text, which the output fills in from the commits, the
cap, the failing lines and the checks. Replace the lines it cannot know:

```
Fixes #<n>.

The cycle of #<n> built <the commits' subjects> and stopped on <cap>.
<the failing lines>

Outside the change: <why>. Taken from the kept workspace onto <default> <sha>.

Changed on top: <one line each, or unchanged>.
Left out: <what, and why, or nothing>.

Checks, with a clean HOME:
- <test file>: passed
- scripts/verify.sh --changed: passed
```

If you amend or add commits, run the checks again and correct the last
section. Then `mw-mem case add <n> <cap> "<cause>" "taken over" "<evidence>"`.

Gotchas, each seen on 2026-10-29/30:

- **The kept workspace can be somewhere else.** After a factory moves host,
  the verb cannot reach the old one. Export by hand, through whatever reaches
  it, and apply onto a new branch. An inner worktree's git directory may be
  stale: use `GIT_DIR` and `GIT_WORK_TREE`.
- **A takeover on a loaded machine can take most of an hour.** When the work
  is committed and small, apply it by hand and let the named tests and CI
  speak, and say so in the pull request.
- **A stray first line in the patch.** What `ssh` or `env.sh` prints before
  the first `From <sha>` line makes `git am` fail with "Patch format detection
  failed". The verb cuts to that line. By hand, do the same.
- **`git am` without `-3` after the default branch moved.** The patch's
  context no longer matches and it fails, though a merge would be clean. The
  verb uses `-3`. A real conflict stops it, exit 2, with nothing kept: settle
  it by hand, keeping both sides' meaning (#1029).
- **A semantic conflict merges cleanly.** Both sides can grow something a
  fixed line range reads, and the merge passes and a test fails (#1085). A
  clean `git am` proves nothing: run the tests of the files both sides
  changed, not only the ones the failing lines name.

## Asking the factory to finish

The chat has no SSH and its App no Contents write on the factory's
repository, so it cannot take a cycle over. From tehas v0.25.1 the factory
opens the pull request itself: an ask on the issue has the poll run
`tehas-cycle finish`, which pushes the kept workspace's commits to
`finish/issue-<n>` and opens a draft (tehas `host/docs/api.md`, "The finish
ask", and `host/docs/operating.md`, "Finishing a stopped cycle").

Ask only when all of these hold:

- The factory's `tehas api` lists the feature `finish`. Read it through
  industry's gate, `ssh $MW_GATE factory api <project>`, as `titles` does.
  Without `MW_GATE`, without an answer, or without the feature, do not ask:
  a factory that lacks it leaves the comment and the label alone. Hand the
  issue to the owner with its link.
- The change is done and the failure is outside it, by the rule of
  `SKILL.md`'s "Unstick a stopped run". Read it from `park-evidence` (the
  cap, the cause, the failing check lines), the issue's declared paths and
  CI on the default branch. The chat runs no tests and the branch is not
  served, so a case that needs a local run or the branch's diffstat to
  settle is not met: hand it to the owner. A failing test in the change's
  own files is never outside.
- The issue has no open pull request, the draft `review-incomplete` leaves
  included, and no cycle of it is running (`status`).
- Under `MW_GRANT=millwright`, the grant holds as it does for a retry: a
  person approved a cycle of the issue, the body is the one they approved,
  nobody outside `TEHAS_ALLOWED_LABELERS` changed the title or text since,
  and the millwright started no more than `TEHAS_MILLWRIGHT_MAX_RETRIES`
  cycles on it since. A fed cycle rests on no approval: hand it to the
  owner. `reserved is <issue>` exiting 0 or 2 stops the ask too.

The ask is a comment, then the label, from the same login:

```
<!-- tehas:millwright issue=<n> action=finish -->
<why the failure is outside the change, one or two plain sentences>
```

The first line is the marker alone, with the issue's own number. The reason
follows and goes into the draft's body as written, so name the cap, the
failing lines and why they are not the change's; an empty reason is
refused. Then, within ten minutes, `gh issue edit <n> --add-label
tehas:finish`. Never edit the comment after: the poll reads only the
asker's newest marked comment that nobody edited after the label.

`tehas:finish` is made by `tehas labels` on the factory's repository, which
is the owner's to run. When the label is missing, `gh` refuses: do not create
it, tell the owner.

The next poll takes the label off and answers with one comment of the bot's:

- `<!-- tehas:finish issue=<n> result=opened -->` and the draft's URL. The
  draft says its gate did not pass. Give the owner its link; from here
  "Feed the line" and "Stuck pull requests" decide, as for any draft.
- `<!-- tehas:finish issue=<n> result=refused -->` and one line of why: no
  kept workspace or branch, no commit of its own, an open pull request, a
  rebase that conflicts, a cycle running, no marked comment, or a rule of
  the grant not met. Do not ask again until that has changed; a new ask is
  a new comment and the label again. Hand the issue to the owner otherwise.
- No answer and the label still on: the poll could not read the ask and
  waits. Leave it; `decisions` shows `wait #<n>: tehas:finish waits: ...`.
  An ask from an account the factory does not allow is ignored with the
  label left on: take it off and hand the issue to the owner.

`decisions` answers each ask taken as the decision `finish`. Record it with
`mw-mem case add <n> <cap> "<cause>" "finish asked" "<the reply's URL or
why>"`.

## Settings as loaded

When the factory fails closed, check what its settings resolve to:

```
ssh ... '<host>' 'source ~/tehas/env.sh; echo "repo=$TEHAS_REPO labellers=$TEHAS_ALLOWED_LABELERS"'
```

Name each setting you print, as above. A loop over `TEHAS_*` or
`PI_ENSEMBLE_*` prints the model keys (`TEHAS_MODEL_KEY_<provider>`).

The settings file is `~/.config/tehas/instance/instance.env` on the host.
Never write to it. If it is wrong, write the restore command for the owner.

## Load

Read the load with `nproc` and `cat /proc/loadavg` on the host, and each
running cycle's `/tmp` with `docker exec <container> df -h /tmp`
(`docker ps` names them). On 2026-10-29 each container could use 47 of the
host's 48 CPUs and had a 4.4 GB tmpfs `/tmp`; most stops after that
evening's resize were time limits and flakes from this, not from
the issues. A CI runner on the factory's own hypervisor times out under
load; the factory's notes name it. Rerun its failed jobs before reading the
failure.

With `MW_REACH=mcp` there is no shell on the host and no MCP tool for the
load yet. Say "load not read" in the report, and treat a gate or CI timeout
as possibly load until a rerun passes or fails again.

## Refusals seen

Agent harnesses have refused: `gh pr merge`, editing bot comments, writes to
host files over ssh, deleting remote branches without the owner's explicit
word. Under auto mode on 2026-10-26, also: taking a label off an issue in
review, closing a pull request or an issue (even superseded ones), and
removing a host's workspaces by exact path, though each had been checked.
On 2026-10-29 a local `rm -rf` of a worktree path that did not exist, put
before `git worktree add`, was refused: leave it out and let the add fail
when the path is taken.
Prepare the command, say why it is safe, and give it to the owner to run with
`!`. Pushing to a cycle's branch was refused too, but pushing a new branch was
not: when a cycle's pull request needs a commit (a conflict fix, a test fix),
put its commits and yours on a new branch and open a pull request from it that
closes the issue (#857 for #852). The old one closes when the new one merges
its commits.

Use that new branch instead of a refresh when a handed-off pull request
conflicts with the default branch: the refresh rebuilds the cycle's
workstreams on the new base, and their commits did not cherry-pick there, so
it parked `consolidated-verify-conflict` both times (#744, #838), while
merging the default branch into the commits took minutes (#1085). A clean
merge can still conflict in meaning: #1085 merged clean and failed a usage
test, because both sides grew a header that a fixed line range prints. Run
the tests of the files both sides changed. A cycle that stops with its change
done: see "Taking over a finished cycle". Keep the bash at or under its
ceiling, which the default branch may have lowered since the cycle ran. A bare
`tehas pause` pauses the factory; it is not a read of the pause flag (`tehas
status` shows it). One was run by mistake on 2026-10-29 and resumed at once.
