# What industry needs of the ticket, blueprint and code host ports

## 1. Purpose and status

This is a draft for tehas's session that writes the one shared set of ports
(tehas T4) and the adapter API under them. Industry adopts that set at its
I4, with GitHub as the only adapter built (the owner, 2026-11-22). Jira must
be able to answer the ticket port later, and GitLab or Bitbucket the
blueprint and code host ports. The ports should be general enough for those
suppliers, and no more general than that.

It is written from the code at the fork of `refactor/coding-standard-v2`,
033fd78a, whose code is industry 1.0.0 (47bd7d6a). Line numbers are at that commit.
A few marked `~` were worked out from unnumbered reads and may be off by a
few lines. Nothing here is decided. It says what industry calls today, in
industry's terms, so the ports can be drawn around it.

Three ports, as the owner set them on 2026-11-22 (tehas-docs,
`wiki/decisions/adapters.md`, "Tickets and issues"):

- **Tickets**, the work level: epics and their parts, stories, states,
  approval, priority, types, blockers, release targets (milestones today),
  and the history of who changed what.
- **Blueprints**, the issues: technical design, the plan, technical
  discussion; an issue's body, its comments and their editors.
- **Code host**: changes (pull requests), their files, checks and merges;
  branches, commits, tags, releases and file contents; repository facts.

Tickets and blueprints were one tracker in the first draft of this file.
In the code they are one thing today: a GitHub issue is both, and every
tracker read and write goes to issues. Section 3 marks each tracker
operation ticket level, blueprint level or both, and says how they link.
The allowed setups: a code host always (GitHub, GitLab or Bitbucket);
tickets from that code host or from Jira; never Jira alone. Blueprints are
always the code host's issues.

Identity and authorization sit beside all three. Several of today's GraphQL
queries read more than one port in one document (the queue read, the review
read, millwright's stale and overlap reads). Splitting the ports splits
those queries, and section 7 says why the adapter, not the caller, must then
own the cost.

## 2. The consumers

**Queue (crates/queue).** Pure code (AGENTS.md rule 4). It decides each
ticket's state from labels, comments, markers, blockers, history and the
open changes that close it. It decides which labels a person's press adds or
removes, which comment it posts and how it closes. It decides the App's
field writes (issue type, blocked-by links, the `epic` label) and the
release passes (milestones, strays, the bump). It makes no call. It needs the
port to give it typed records it can read without a network, and to take its
decisions as typed writes.

**Release targets and milestones (queue::milestone, queue::release,
workshop::milestones).** Industry keeps three open targets per project
(current, next, backlog), named `X.Y Adjective Animal`. It creates, retitles
and closes them, moves tickets between them, counts open and closed members,
and decides a release from closed tickets, their close reason and type, and
the open changes that name them. It reads tags, opens a version bump change,
merges it at a known head and tags the merge commit.

**Millwright (crates/millwright, skills/millwright).** Batch runs as the App:
syncs a ticket and comment index since a cursor, lists parked tickets, reads
one ticket whole with label history and comment edits, checks whether an
answer's author may write, posts a decision comment and moves labels. Its CLI
verbs, run as whoever `gh` is signed in as, read open changes with linked
tickets and checks, stale candidates, release tracking tickets, epics and
their parts across repositories, tags and releases, and file findings in a
backlog. The skill also tells the agent to run `gh` by hand (section 8).

**Workshop (crates/workshop).** The largest consumer. Its sync is the queue's
read. Its ticket page reads one ticket whole, every 15 s at most. People's
presses write labels, comments, closes, text edits, milestone moves,
sub-ticket links and question ticks as the person. Its passes write fields
and milestones as the App. It holds the App key, mints tokens for the agent,
the wizard and the patrol, and runs the people's OAuth sign-in.

**Concierge (crates/concierge).** Anonymous only. A gate asks whether a
factory's repository is public (every 600 s). Tool reads fetch one ticket
with its last five comments and search tickets by words. It hands a visitor
a link to the site's new-ticket form.

**Wizard (crates/wizard).** Reads one ticket and searches, with a short-lived
read token the workshop mints, or anonymously. Keeps a shallow git checkout
of the default branch. Sign-in, permissions and filing go through the
workshop's `/wizard/*` routes; the wizard never holds a site credential of
its own beyond the read token.

**Engineer (crates/engineer).** As the App, narrowed: lists changes merged
since a cursor, reads one merged change with its files and review comments,
counts open findings in a backlog, searches for an earlier finding, files a
new one or comments on an old one.

**Fleet (crates/fleet).** Library surface with no production caller yet: as
the operator's own token, fetches and pushes a settings branch, opens a
change for it, and reads industry's latest release and its files.

**Industry's host setup (crates/industry, deploy/install).** Creates the App
from a manifest code, waits for its installation, checks its permissions,
mints read tokens for release and skill repositories, downloads signed
release files and tarballs, resolves tags, clones settings and tools, and
hands the App key to factories. Its loop reads each factory's open changes
every 120 s for the wip count and the refresh scheduler, and files field
reports (`om`).

**Obeya, through the workshop.** Obeya never calls the site. Its routes in
the workshop read tickets (through the workshop's kept reads), check each
person's standing on the repository on every route (kept 5 min), check
whether an asker's login may write, and write as the person: file tickets
with sub-tickets, comment, mark a problem, move release targets, prepare and
merge a release.

## 3. Tickets and blueprints

Types used below. `Ticket` is a number in one project. `Login` is an
account name as the site gives it (section 5 on the App's two forms). `At`
is a time in seconds. `Label` is a name. `Target` is a release target
(milestone): number, title, due, open, open and closed counts. "Whole" means
the adapter says whether a list was cut.

Level says which port an operation belongs to. **Ticket**: queue states,
approval, priority, types, blockers, release targets, epics and their
parts, and the history of those. **Blueprint**: technical design, the plan,
discussion threads, comments on a blueprint. **Both**: the operation reads
or writes the two at once today, because one GitHub issue holds both. The
queue's issue read is the main case: in one query it reads the labels,
type, target, parts, blockers and label events (ticket), the title, body
and last 100 comments (blueprint), and the open changes that close the
issue (code host). Split, it becomes a ticket read and a blueprint read,
joined by the link below.

Priority is barely on the site today. Industry's order of work is its own
(`queue::Order`, `crates/queue/src/pick.rs:82`), kept in the workshop's
store (`crates/workshop/src/store.rs:193`) and handed to the factory with
`tehas factory order` (`crates/workshop/src/watch.rs:717-748`). The site
gives only the `urgent` label and the Bug type, read by
`queue::release::urgent` (`crates/queue/src/release.rs:477`). Both are
ticket level.

| Operation | Level | Inputs | Needs back | As whom | R/W | Cost today |
| --- | --- | --- | --- | --- | --- | --- |
| List open tickets (the queue read) | both, and the code host | project | per ticket: number, kind (ticket or change), title, body, author, created, updated (opaque, compared for equality), type, target, labels, sub-tickets, blockers (below), last 100 comments (below), last 100 label events (below), open changes that close it (number, head branch, labels) | App | R | The heaviest read: 64% of points before v0.37.6. 50 a page, up to 40 pages. Floored to one per 120 s unless a person pressed |
| Read one ticket whole | both, and the code host | project, number | number, title, state, url, body, author, created, closed time, target title, labels, blockers (as above), last 100 comments, last 100 label and close events, cross-references from changes, up to 5 closing changes (open or closed) with state, merged time and merger; or NotFound. Millwright's read: every comment (id, author, created, last edit, editor, body) and every label and rename event, paged whole | App (page, millwright batch) | R | Kept 15 s per ticket, single-flight. Every press reads it again |
| Read one ticket, cut | both | project, number | number, title, state, labels, body (cut), last 5 comments (cut), whether it is a change; or NotFound. The wizard's routes also read its history, 100 events a page, up to 10 pages | anonymous (concierge), read token (wizard), person (wizard's routes, Obeya) | R | Per tool call; per wizard route |
| Comments of a ticket | blueprint; the markers in them are read as ticket facts | ticket | id, author, last editor (none when unedited), created, edited, body, url | App | R | Inside the queue read today, last 100; a full window of 100 is taken as possibly cut (`workshop/src/fields.rs:196`). Millwright reads them all, paged |
| Comment edit history | blueprint | ticket | per comment: each edit's time, editor, diff | App | R | Debug output only |
| Blockers of a ticket | ticket | ticket | total count, and each: number, open, project; whole | App | R | Inside the queue read, 50, cut detected |
| Change history | ticket | ticket | per event: kind (label added/removed, type set/changed/removed, blocker added, renamed, closed), the label or value, actor (may be none: deleted account), time; whole | App | R | Inside the queue read (100) and the fields read (20 and 25); millwright pages it |
| Changed since | both | project, cursor | tickets and changes updated since: number, kind, merged, title, body, state, close reason, labels, created, updated, closed; and comments updated since: ticket, id, author, created, updated, body; a new cursor | App | R | Millwright index, once a run, incremental |
| Changed at all (check) | both, a token per port | project, last token | changed or not, new token | App | R | Planned (plan doc phase 2): one REST conditional request, a 304 is free |
| Tickets by label | ticket | project, label, open | numbers | App or caller | R | Millwright parked list, sweep's ready count |
| Several tickets by number | ticket | project, numbers | per number: kind, state, updated, labels; or Unread for that number alone | caller | R | Millwright asks, approvals; 50 a query |
| Closed since | ticket, and the code host | project, time | number, title, type, close reason, labels, sub-ticket count, target, closed time, closing changes merged with size | App | R | Achievements every 600 s; milestones pass |
| Members of a target | ticket, and the code host | project, target | every ticket: number, title, open, close reason, type, labels, closing change numbers; refuse a node it cannot name | App | R | Only when counts say a release may be done |
| Search tickets | both | project, words, open or closed | number, title, open | anonymous, App, person | R | Concierge and wizard per tool call; engineer per finding; search budget |
| Find my recent filing | both | project, creator, since | number, url, title, first body line | person | R | Lost-press recovery only |
| Find by marker | ticket | project, label, marker text | number | App | R | `om` retry only |
| List types | ticket | organisation or project | id, name | App | R | Kept 600 s |
| List targets | ticket | project | number, title, due, open, open count, closed count | App | R | Several a milestones pass (300 s); ETag 304 is free |
| Add and remove labels | ticket | ticket or change, add set, remove set | done; removing an absent label is done | person (press, Obeya), App (the sync's `epic` label, millwright batch, `om`) | W | One per press, plus one per removed label |
| Ensure a label exists | ticket | project, name, colour, description | done; already there is done | App, person | W | Rare |
| Post a comment | both: a hold or decision is a ticket act, a reply in a discussion is blueprint | ticket, body | comment id, url | person, App | W | One per press |
| Edit a comment if unchanged | blueprint; a question's tick is read as a ticket fact | comment id, before, after | done, or Conflict (changed, gone) | person | W | Two calls; GitHub has no conditional update, a window remains |
| Close with a reason | ticket | ticket, completed, not planned, or duplicate of n | done | person | W | One per press; a refused duplicate (422) is retried as not planned |
| Edit title and body | both: the title is the ticket's, the body the blueprint's | ticket, title, body | url | person (wizard, Obeya), caller (millwright release, as `gh` is signed in) | W | Not conditional today; an edit between read and write is lost |
| Open a ticket | both | project, title, body, labels | number, url | person (wizard, Obeya, debug), App (`om`, engineer), caller (millwright `file`, as `gh` is signed in) | W | Once per draft, made idempotent by the caller |
| Set type | ticket | ticket, type | done, or Refused | App | W | Within 20 writes per 120 s |
| Add and remove a blocker link | ticket | ticket, blocker (same project) | done, or Refused (for example a cycle) | App | W | Within 20 writes per 120 s; a refusal held 24 h |
| Make a sub-ticket | ticket | parent, child | done; already linked is done | person | W | Two calls (the child's internal id) |
| Create a target | ticket | project, title | number | App | W | Rare |
| Retitle, close or reopen a target | ticket | target, title or state | done | App, person (Drop) | W | Rare |
| Set a ticket's target | ticket | ticket, target | done | App (passes), person (moves) | W | Strays within 20 a pass |
| May this login write | identity, on the project of either port | project, login | yes or no | App | R | Per unknown login; kept 5 min in Obeya, not cached in millwright |

The writes the queue decides for a person's press come as one `Step`
(`crates/queue/src/ticket.rs:247-262`): a comment (or, for an answer, a
tick saved in place of it), labels to remove, labels to add, an optional
close. Today the workshop applies them in
that order and not atomically, so a later failure leaves the comment posted.
A port can keep the order but should report which parts were applied. With
tickets apart from blueprints, a `Step` can touch both: the labels and the
close are ticket writes, and the comment goes to whichever holds it (a hold
is a ticket act). On a Jira setup the parts land in two systems, which makes
the report of applied parts a must.

### The links

**Ticket to blueprint.** On GitHub alone a ticket and its blueprint are the
same issue, so the link is the issue number and nothing stores it. The
ports should carry it as a value all the same (a ticket's blueprints, a
blueprint's ticket), so no caller assumes the two numbers are equal. Where
the link is kept when they are not the same thing (by tehas, not by one
supplier), and whether a cycle takes a blueprint, or a ticket directly when
there is none, are open for tehas's session (tehas-docs,
`wiki/decisions/adapters.md`). A ticket may have more than one blueprint;
industry's code never needs that today.

**Change to blueprint.** A change names the issue it closes: GitHub's
`closingIssuesReferences` and `closedByPullRequestsReferences`, read in
the queue read, the review read and millwright's reads, and the cycle's
branch `feature/issue-<n>` (`crates/queue/src/pull.rs:13`, `:60`). That
issue is the blueprint, and both ends are on the code host, so this link
stays inside one supplier in every allowed setup. The queue's "open changes
that close it" is then ticket to blueprint to change. A merge closes the
blueprint on GitHub by itself; on a Jira setup the ticket's move to done
is a ticket write someone has to make (open for tehas's session: the
factory, industry or the ticket adapter).

### The Jira setup

Tickets in Jira; blueprints and changes in GitHub. Not built in 2.0.0, but
the ports must not rule it out:

- **Ticket level in Jira:** states and approval (a workflow transition or a
  field, where GitHub has a label), priority (Jira's field, where GitHub
  has `urgent`), types, blockers (issue links), release targets (fix
  versions, where GitHub has milestones), epics and their children, and the
  changelog with its actors.
- **Blueprint level in GitHub:** the issue's body and comments: the design,
  the plan, the factory's questions and their ticks, discussion.
- **Code host in GitHub:** changes, checks, merges, tags, releases.
- **Identity:** one person may have two accounts, a Jira one and a GitHub
  one. The authorization rule (section 5) reads the actor of a ticket act
  from Jira and of a blueprint comment from GitHub. Matching them is open
  for tehas's session.
- **Markers:** a hold marker is a ticket act and goes with the ticket; a
  question marker is the factory's, written where it works, on the
  blueprint. Where each kind lives is question 4 of section 9.
- **Budget:** the queue read crosses two suppliers, each with a budget of
  its own. Each adapter owns its own (section 7); the join by the link is
  the caller's or a thin layer's over both.

## 4. The code host

| Operation | Inputs | Needs back | As whom | R/W | Cost today |
| --- | --- | --- | --- | --- | --- |
| List open changes | project | total, and each: number, title, head branch, head commit, author (and whether a bot), from a fork, draft, mergeable (yes, conflict, unknown), labels, changed files (count and paths, whole), the tickets it closes (number, body, labels), created, last edited; refuse past a bound | App (loop, workshop), caller (millwright) | R | Loop every 120 s per factory, 1 to 4 pages of 25; uncached |
| Labels of open changes | project, or change ids | id, labels | App | R | Per sync when a ticket has a closing change |
| Changed files of a change | change | paths, total, whole | App, caller | R | Per sync when changes refresh; per overlap call |
| One change | change | state, merged, merge commit, merger, head, mergeable and its reason, url | App | R | Per milestones pass while a bump waits |
| Changes merged since | project, time | number, url, head branch, author, merged, updated, and the tickets each closes | App, caller | R | Engineer every 5 min, no ETag; millwright release show |
| A merged change for scoring | change | title, body, changed count, files (name, added, deleted), review comments (author, path, body) | App | R | Three calls a cycle |
| Change activity | change | last 50 events: kind, time, actor, commit time | caller | R | Millwright stale |
| Checks at a commit | project, commit | each check's status and conclusion, combined status; Unreadable, never a pass | caller | R | Per stuck change |
| Retitle a change | change, title | done | caller | W | Rare (old prefixes) |
| Close a change unmerged | change | done | App | W | Rare |
| Merge at a head | change, expected head | done, or Conflict (head moved), or Refused (not mergeable, may not) | person | W | One per release press |
| Default branch and its head | project | branch name, commit | App | R | Per bump |
| File at a ref | project, path, ref | text (UTF-8) | App, deploy token | R | Per bump, per deploy read |
| Commit files on a branch and open a change | project, base commit, files, branch, title, body | change number, url; refuse when the branch exists and is not industry's own bump, or an open change uses it | person or App | W | Five to ten calls a bump |
| Branch exists | project, branch | yes or no | caller | R | Agent, by hand |
| Compare | project, base, head | identical, behind, ahead, diverged | person or App (as the bump) | R | Bump branch check, with a read of the branch's head and its commit |
| Tags | project | names (optionally newest by date, with its date, annotated or not) | App, deploy token, anonymous | R | Per milestones pass; ETag 304 free |
| Create a tag | project, name, commit | done; same tag on the same commit is done; Conflict when elsewhere | App | W | Once per release; lightweight today |
| Resolve a tag | project, tag | commit (peeling annotated tags) | App read token, anonymous | R | Per skills repo per upgrade |
| Releases | project | latest published tag; a tag's files (name, id), draft, published time; recent releases | App read token, operator, anonymous | R | Per upgrade, create, check |
| Download a release file | project, tag, name | bytes (bounded size and time) | as above; the credential goes to the API origin only | R | Per create or upgrade |
| Source archive at a commit | project, commit | tarball bytes | App read token, anonymous | R | Per skills repo per upgrade |
| Repository facts | project | public or private, issues on, archived, default branch | anonymous (gate), App, person | R | Gate every 600 s per factory |
| Clone, fetch, push over git | project, ref, credential | a working tree; a pushed branch | App read token, deploy key, operator, anonymous | R/W | Not counted against the API |

## 5. Identity and authorization

There are three ways to act today, and the ports need all three.

1. **The App installation.** The App signs a short JWT with its key, finds
   its installation on a project's owner, and mints an installation token.
   The token can be narrowed to some repositories and permissions: the
   agent's scope (tickets and changes write, contents and metadata read),
   read only (contents), or the wizard's (contents, tickets, metadata read
   on one repository). Tokens are kept per owner and scope until 5 minutes
   before they expire, about an hour. The workshop writes them into a `gh`
   config for the agent, the settings pull and the patrol, every 60 s.
   Factories receive the App key and id and mint their own.
2. **A person's token.** The workshop runs the OAuth web flow, exchanges the
   code for a user token, reads the login, and keeps the token in memory
   only (12 h idle). Every press, answer, filing, text edit, move, merge and
   bump on a press goes as the person. A 401 on any of them ends all that
   login's sessions. Fleet and millwright's CLI use whoever `gh` is signed in
   as on the machine (`gh auth token`).
3. **Anonymous.** The concierge, the wizard without a token, public release
   reads, the App manifest conversion (the code is the credential) and
   `is_org`. Anonymous reads share 60 core requests an hour per address and
   10 searches a minute.

The adapter should expose these as three kinds of actor, not as tokens:
`App { scope }`, `Person { session }`, `Anonymous`. Minting, keeping and
renewing tokens belongs to the adapter. GitLab can answer the same three
with a group or project access token (or an OAuth application) for the App,
a user OAuth token for the person, and unauthenticated reads.

**The account behind a change.** The queue and tehas decide by who did
something, not only what was done. The port must name the actor of every
event and comment, and the last editor of a comment:

- A label added by the App counts as the App's (either form of its login).
  A label only the factory writes counts as the factory's, whoever added it.
  Any other label counts as the person's who added it
  (`queue/src/ticket.rs:291`). An event with no actor (a deleted account) is
  read as the factory's.
- A question's answer is taken from the comment's last editor. A tick by an
  account tehas would not count is no answer (`queue/src/question.rs:13-14`).
  This is why a person's tick must go as the person.
- A hold or blocked marker counts only from a counted account, and is void
  when another account edited it (`queue/src/blocked.rs:206-232`).
- A blocked-by link or a type is the App's to retract or reset only when the
  newest event for it was the App's (`queue/src/fields.rs:41-51`). A
  person's stands.
- Millwright counts an answer only from an account that may write to the
  repository (`millwright/src/run.rs:80`).

The App's login comes back as `<slug>[bot]` from REST and as `<slug>` from
GraphQL. Industry matches both (`settings::same_login`,
`millwright/src/github.rs` `login_of`). The port should return one canonical
`Login` and a kind (`App`, `Bot`, `Person`, `Unknown`), and say "this is the
App" itself, so no caller compares strings.

**The authorization rule**, as the code applies it: an act counts when its
actor is the App, the factory, or a person with write access to the
project, and when no other account changed it since. The port needs to give
the actor and the last editor, and to answer "may this login write". It
should not decide the rule; that stays in the pure queue.

## 6. Failures

What the callers handle today, by kind:

| Kind | Where | Handling today |
| --- | --- | --- |
| Timeout, unreachable, broken answer | every client | 20 s per request (10 s for the loop's whole review read), 16 MiB cap. Never retried in place; the next pass is the retry. A write is sent once |
| Rate limit spent | `github-client/src/limit.rs` | 403 or 429 with remaining 0, retry-after, or the words; GraphQL `RATE_LIMITED`. The owner's budget (REST, GraphQL, search) is held until reset and later calls fail at once. Only App installation tokens are held; person, JWT and bare `Http` calls are not. Anonymous has its own wait, and a search refusal wrongly holds core reads too |
| 401 | workshop, wizard, fleet, reviews | Person: end all their sessions, matched by the text "GitHub answered 401 " (`workshop/src/obeya.rs`). App: forget the installation and tokens, look up again (`reviews.rs:478`). Fleet: no credential, exit 78 |
| 403 | merge, standing, debug reporter | "Your account cannot merge"; may not read; may not file |
| 404 | ticket read, label delete, collaborator check, gate, comment tick | Not found page; label already gone is done; not a collaborator; private; Conflict on a tick |
| 409 | merge | Head moved |
| 405 | merge | Not mergeable |
| 410 | concierge, wizard | Issues off or gone |
| 422 | label create, close, sub-ticket, tag, branch, mint, link mutation | Already there is done; a duplicate close is retried as not planned; tag on the same commit is done; a bump branch already there is moved to the bump when it is an earlier industry bump with no open pull request, else refused; App not installed on all repositories; a validation refusal (a cycle) is held and not retried |
| GraphQL errors with partial data | `Client::graphql` fails on the first; millwright's asks and parts read per field | Mostly fail whole; three readers take partial answers on purpose |
| Odd answers | everywhere | Missing nodes, totals that do not add up, repeated cursors, too many pages, a list past its bound, mergeable unknown, a node with no number: fail closed, never a partial list as whole. One read fails open today: millwright's park evidence turns a failed events read into "no changes" (`factory/mod.rs:948`) |

Several callers parse the status out of an error string. That is the thing
R6 should end. The adapter should answer each call with a value or one of a
few named outcomes:

| Outcome | Meaning | What callers do with it |
| --- | --- | --- |
| `NotFound` | the ticket, change, comment, target or project is not there, or is not visible to this actor | a 404 page; an absent label counts as done |
| `Conflict` | a conditional write lost: the comment changed, the head moved, the branch or tag is elsewhere | tell the person to read again |
| `Refused { reason }` | the site will not take this write for good (validation, a cycle, not mergeable) | remember it, do not retry until an input changes |
| `Forbidden` | this actor may not do this | say so in a sentence; never widen the actor |
| `SignedOut` | the person's credential is no longer good | end that login's sessions |
| `Spent { until }` | the budget for this actor and kind is out | wait; show the time |
| `Unavailable { reason }` | a passing failure: timeout, 5xx, broken answer | the next pass retries |
| `Unread` | the answer could not be read whole (cut, inconsistent, too large) | fail closed, as "changed" or "held" |

`AlreadyDone` is better folded into success (label absent on remove, label
or link present on add, tag on the same commit), so callers do not repeat
that logic. A batch read returns these per item, as millwright's ask read
does now. A write that has several parts (a press's `Step`, a bump) says
which parts were applied before it stopped.

## 7. The budget

One App installation serves the workshop, industry's loop and the factories
of one owner, and they share its 5,000 GraphQL points an hour. Before
v0.37.6 the busiest installation spent about 6,200 an hour
(`docs/plans/2026-11-19-github-reads.md`):

| Reader | Points an hour | Share |
| --- | --- | --- |
| Queue sync's full open-issue read (`workshop/src/github.rs` `ISSUES_QUERY`) | about 3,960 | 64% |
| Review read (`industry/src/reviews.rs`) | about 1,000 | 16% |
| Fields pass | about 600 | |
| Milestones pass's epics | about 430 | |

v0.37.6 added a per-caller meter (`github-client/src/meter.rs`), the 120 s
sync floor (`queue/src/budget.rs:33`), cheaper issue pages with the closing
changes' labels asked apart, review pages of 25, a short read cache cleared
by any write this client sends to the repository, as the App or as a person, and ETags on REST lists. The estimate
after is 2,000 to 2,500 an hour, not yet measured. Other bounds today: 20
field writes per 120 s window (`budget.rs:13,19`), and a separate 20 strays
per milestones pass (`milestones.rs:1422`), a refused link held 24 h, refresh asks re-sent after 600 s, the control
loop every 30 s, the milestones pass every 300 s, achievements every 600 s.

Costly reads outside the meter: every request through `Client` with a
person's token or the App's JWT (the meter counts only kept installation
tokens, `lib.rs:687`), millwright's `Gh` (stale, pulls, overlap, parts), the engineer's findings route, fleet, release downloads and every
anonymous read. Nothing there reads the cost.

What the adapter must own:

- **Cost per call.** Once the ports split today's hybrid queries, a caller
  could ask the queue read as tickets, then changes, then labels, and spend
  more. The adapter should take the whole question ("the open tickets with
  their closing changes") and decide how to ask it on its site.
- **Paging and bounds.** Callers give a bound and get a whole answer or
  `Unread`. The adapter pages. Callers never see cursors except the change
  cursor below.
- **Caching and conditional requests.** ETags, the kept read with
  invalidation on its own writes, and the planned change check per project.
  The change check's token should be a port value readers can compare, so a
  reader can skip a read (plan phase 2). A push (webhooks) can later feed the
  same token.
- **Holding a spent budget** per actor and kind, for every actor, including
  anonymous search apart from anonymous core.
- **Metering** by caller name, as today, for every path.
- **Token minting and renewal** (section 5).

What stays with callers: how often to ask (floors, passes, the 20-write
budget), because that is policy and is tested in the pure queue.

## 8. GitHub-only things and neutral names

| Today on GitHub | What it means to industry | A neutral port name |
| --- | --- | --- |
| `tehas:ready`, `tehas:plan`, `tehas:refine`, `tehas:finish` labels | a person asks the factory to start, plan, refine, finish | acts: `start`, `plan`, `refine`, `finish`, recorded as labels by the adapter. GitLab has labels too, so the same names work |
| removing `tehas:ready` (and `tehas:blocked`) with a hold comment | hold; release puts them back | act `hold` / `release`, carrying the reason |
| `tehas:running`, `tehas:refreshing` and other factory labels | the factory's state, never written on an issue by industry (`ticket.rs:262-274`); the millwright mirrors `tehas:running`, `needs-human-attention` and `tehas:awaiting-merge` onto the factory's pull requests (`queue/src/pull.rs:17`) | read-only state from the factory, ideally through the factory API rather than labels |
| `needs-human-attention` (factory state, `ticket.rs:273`), `tehas:millwright-escalated`, `epic`, `om`, `concierge`, `bug`, `urgent` | parked, handed to a person, an epic, a field report, a priority | acts or kinds; `epic` may be a type |
| `<!-- industry:hold ... -->`, `<!-- tehas:question ... -->`, blocked and part markers in comments and bodies | machine-readable notes inside human text | a `Marker { kind, fields, author, last editor }` the adapter extracts. Both sites have comments (notes) with editors |
| tick boxes in a question comment | a person's answer | `answer(question, choice)` as a conditional comment edit |
| issue types Feature, Bug, Task, Epic | kind of work | `Kind`; GitLab has issue, incident, task, epic (group level) |
| sub-issues | an epic's parts | `parts(ticket)`; GitLab: child items or epic issues |
| native blocked-by links | waits on | `blockers(ticket)`; GitLab: "is blocked by" links |
| milestones named `X.Y Adjective Animal` | release targets current, next, backlog | `Target { number, title, due, open, counts }`; GitLab has milestones at project and group level |
| close reasons completed, not planned, duplicate | why a ticket closed | `CloseReason`; GitLab has none native, so the adapter may record it with a label or note |
| "Duplicate of #m." first in a comment | GitHub marks the duplicate | `close(ticket, Duplicate(m))`, the adapter writes what its site needs |
| `closedByPullRequestsReferences` / `closingIssuesReferences`, `feature/issue-<n>` branches | the link between a blueprint and a change | `ChangeLink { blueprint, change, closes: bool }` in both directions, kept as one fact. GitLab: "closes" in the merge request description and related merge requests. Both ends are on the code host in every allowed setup; a ticket in Jira is reached through its blueprint (section 3, "The links"). Where a cycle takes a ticket with no blueprint, the head branch name is the only link both ends hold, so the port should treat it as a fallback the adapter may use |
| `mergeable` CONFLICTING / MERGEABLE / UNKNOWN | can the change merge | `Mergeable::{Yes, Conflict, Unknown}` |
| `<slug>[bot]` vs `<slug>` | the App's login | `Actor { login, kind }` (section 5) |
| `owner/name#n`, github.com links, `@` mentions | references that leave back-links (`ticket-text`) | the adapter renders neutral text for its site; `ticket-text` already has the rules |
| new-ticket URL with title and body | the concierge's link | `new_ticket_link(project, title, body)` |
| collaborators permission | may write | `may_write(project, login)` |
| `rateLimit { cost }`, points | budget | adapter-internal (section 7) |

## 9. Open questions for tehas's session

1. One adapter crate per site under all three ports, or one per port per
   site? The budget argues for one per site, because the cheap form of the
   queue read crosses all three on GitHub.
2. Does the port hand the queue raw records and let the pure code decide, as
   now, or does it give derived facts (for example "newest counted marker")?
   Industry prefers raw, typed records, so rule 4 holds.
3. Should factory state (`tehas:running` and friends) stay labels the
   ticket port reports, or come from the factory API only?
4. Where do markers live: still in comment text, or as a port value the
   adapter stores however its site allows?
5. Close reasons and the duplicate link on a site without them: a label, a
   note, or a port that says "not supported"?
6. Is a conditional comment edit a port promise (compare then write) with a
   known race on GitHub, or a capability the adapter declares?
7. Is the change check (section 7) part of the port now, so a push can feed
   it later, or an adapter detail?
8. How is a person's session handed to the adapter, given the workshop keeps
   person tokens in memory only and the wizard holds only a short-lived read
   token the workshop mints, never a person's token?
9. Cross-project blockers and parts (another repository, or another site):
   name them, or read them as `Elsewhere` and hold, as now?
10. Is the bump (commit files on a branch, open a change) one code host
    operation, or a sequence the caller drives? Today it is not atomic.
11. Git transport (clone, fetch, push) and release downloads: in the code
    host port, or a separate fetch port with only a credential from it?
12. The `gh` commands in the millwright skill (below): does the port give
    the agent a CLI, or does the agent keep `gh` and `glab`?
13. Where is the ticket-to-blueprint link kept when they are not one issue,
    and does a cycle take a blueprint, or a ticket when there is none
    (section 3, "The links")?
14. On a Jira setup, who moves the ticket when its change merges: the
    factory, industry, or the ticket adapter on its own?
15. One person with a Jira account and a GitHub account: how does the
    authorization rule (section 5) know they are one?

## Appendix: callers by operation

T: ticket. B: blueprint. C: code host. I: identity. Where an operation is
both T and B, it reads or writes one GitHub issue for both today (section
3). Paths are under `crates/` unless
they start with `skills/`, `deploy/` or `.github/`.

| Operation | Port | Callers (file:line) |
| --- | --- | --- |
| List open tickets (queue read) | T+B+C | workshop/src/github.rs:2636, :1325, :1772, :43 (query); watch.rs:393, :225; queue/src/ticket.rs:100, :121, :305; pick.rs:1-150; stall.rs:59-61, :118; line.rs:50; epic.rs:12, :42; paths.rs:1-30; release.rs:477 |
| Read one ticket whole | T+B+C | workshop/src/web.rs:2913, :2932, :2981, :3355, :3421, :3806, :3860, :3868, :4064, :316; github.rs:105 (query); ticket_chat.rs:108; assistant.rs:561, :581; web/obeya.rs:1091, :1180, :1214, :1357, :1497; web/debug_output.rs:78; queue/src/ticket.rs:490-505, :615; millwright/src/run.rs:195, :273; millwright/src/main.rs:694, :701; millwright/src/github.rs:828 |
| Read one ticket, cut | T+B | github-client/src/anonymous.rs:283, :308, :322; concierge/src/tools.rs:183; concierge/src/reach.rs:305; wizard/src/tools.rs:289, :475; wizard/src/issues.rs:50; wizard_api.rs:353; web/obeya.rs:1610; millwright/src/github.rs:1120 |
| Comments, markers | B; markers read as T | queue/src/blocked.rs:130, :147, :206; ticket.rs:703, :719; fields.rs:28-32; millwright/src/factory/read.rs:314 |
| Comment edit history | B | workshop/src/web/debug_output.rs:104; github.rs:124 |
| Blockers | T | queue/src/blocked.rs:265, :280, :319; fields.rs:35-56; ticket.rs:143-146; millwright/src/factory/read.rs:628, :711 |
| Change history | T | queue/src/ticket.rs:291, :654, :719; epic.rs:24-34; fields.rs:41-44, :51; wizard_api.rs:371; web/debug_output.rs:322; millwright/src/factory/read.rs:274; skills/millwright/adapters/tehas/README.md:346 |
| Changed since (index) | T+B | millwright/src/run.rs:55, :61; github.rs:916, :947; industry/src/millwright.rs:229 |
| Changed at all (check) | T+B | planned: docs/plans/2026-11-19-github-reads.md phase 2 |
| Tickets by label | T | millwright/src/run.rs:194; github.rs:816; factory/read.rs:119, :141; factory/mod.rs:611, :854 |
| Several by number | T | millwright/src/github.rs:1471; mem/ask.rs:165, :216, :311; approvals.rs:191, :208 |
| Closed since | T+C | workshop/src/watch.rs:960; github.rs:142, :1780; milestones.rs:952; queue/src/milestone.rs:427-439, :445 |
| Members of a target | T+C | workshop/src/milestones.rs:1039, :1133; github.rs:1685, :2171; queue/src/release.rs:450-455, :844-857, :916, :939; web/obeya.rs:767 |
| Closed members of a target | T | workshop/src/milestones.rs:234, :1550, :1671, :1684; github.rs:1820, :1829 |
| Search tickets | T+B | github-client/src/anonymous.rs:357; concierge/src/tools.rs:187; reach.rs:320; wizard/src/tools.rs:463; issues.rs:35; millwright/src/github.rs:1291; file_issue.rs:324, :369; engineer/src/findings.rs:419, :466, :528, :538, :552 |
| Find my recent filing | T+B | workshop/src/wizard_api.rs:620, :705 |
| Find by marker | T | industry/src/om.rs:246, :322 |
| List types | T | workshop/src/fields.rs:31, :479; queue/src/fields.rs:64-72, :153, :178 |
| List targets | T | workshop/src/milestones.rs:841, :894, :929, :947, :973, :992, :1129, :1596, :2111; github.rs:1731; queue/src/milestone.rs:295, :307, :340, :361, :384, :400, :420; release.rs:384, :404, :433 |
| Add and remove labels | T | queue/src/ticket.rs:351, :433-479, :517, :584; workshop/src/web.rs:3946; github.rs:1433, :2650; web/obeya.rs:1652, :1754; millwright/src/run.rs:295, :297, :305; github.rs:977, :1011; industry/src/om.rs:369; skills/millwright/adapters/tehas/README.md:558-575 |
| Ensure a label | T | millwright/src/run.rs:261; github.rs:989, :1320; file_issue.rs:389; industry/src/concierge.rs:511, :655 |
| Post a comment | T+B | queue/src/ticket.rs:376-409, :447, :570-576, :684; workshop/src/web.rs:2669, :3756, :3894, :3946; web/obeya.rs:1303, :1310, :1382; wizard_api.rs:788; millwright/src/run.rs:285; github.rs:968, :1355; file_issue.rs:422; engineer/src/findings.rs:489; industry/src/om.rs:291, :359 |
| Edit a comment if unchanged | B | queue/src/question.rs:33, :56, :84; ticket.rs:237-245; workshop/src/web.rs:3939; ticket_chat.rs:127; github.rs:1493 |
| Close with a reason | T | queue/src/ticket.rs:209-230, :256-258, :524; workshop/src/web.rs:3894, :3946; wizard_api.rs:803 |
| Edit title and body | T+B | workshop/src/wizard_api.rs:848, :880, :936; web/obeya.rs:1485; web.rs:3341; millwright/src/release.rs:765, :797, :823, :841, :843; github.rs:1129; skills/millwright/adapters/tehas/writing-issues.md:122-123 |
| Open a ticket | T+B | workshop/src/wizard_api.rs:651; web.rs:1474; web/obeya.rs:1727; web/debug_output.rs:276; wizard/src/web.rs:1056; millwright/src/file_issue.rs:390; github.rs:1339; engineer/src/findings.rs:500, :565; industry/src/om.rs:287, :340 |
| Set type | T | queue/src/fields.rs:119-133; workshop/src/fields.rs:605 |
| Blocker links | T | queue/src/fields.rs:96-147, :187, :196-269; graph.rs:45; workshop/src/fields.rs:499, :615, :634 |
| Sub-ticket | T | workshop/src/web/obeya.rs:1622, :1748 |
| Create a target | T | queue/src/milestone.rs:254, :272, :307; release.rs:415-433; workshop/src/milestones.rs:1364, :1536; github.rs:1858 |
| Retitle or close a target | T | queue/src/milestone.rs:420; release.rs:415-433; workshop/src/milestones.rs:910, :1355, :1530, :1646; github.rs:1880; web.rs:4288 |
| Set a ticket's target | T | queue/src/release.rs:~600, :633, :644, :671, :692, :~810; milestone.rs:445; workshop/src/milestones.rs:955, :986, :1441, :1491, :1619; github.rs:1910; web/obeya.rs:823, :922, :1028, :1761 |
| May this login write | I | workshop/src/web/obeya.rs:254, :301, :383, :1106, :1113, :1360, :1366; github.rs:947; millwright/src/run.rs:80; github.rs:893 |
| Standing of a person | I | workshop/src/wizard_api.rs:211, :301, :530, :561, :604, :746; web.rs:1472, :1553, :3213, :3341; web/obeya.rs:225, :1067, :1485, :1727; web/debug_output.rs:199, :231, :268 |
| List open changes | C+T+B | industry/src/reviews.rs:441, :521; main.rs:2291; control/src/refresh.rs:47-119, :~265, :~360, :~440; decision/src/lib.rs:~59-74, :~155; millwright/src/main.rs:488; pulls.rs:111; github.rs:744 |
| Bodies of chosen tickets | B | industry/src/reviews.rs:199, :545 |
| Labels of open changes | C | workshop/src/github.rs:64, :74, :1210 |
| Changed files | C | workshop/src/github.rs:2459, :2667; millwright/src/github.rs:561; main.rs:718 |
| Change label and title in step | C | queue/src/pull.rs:17, :31, :43, :52, :62; millwright/src/pulls.rs:123, :128, :141; github.rs:782, :791, :795 |
| Stale candidates | C+T | millwright/src/main.rs:575; stale.rs:233, :378; github.rs:714 |
| One change | C | workshop/src/milestones.rs:824, :2099; github.rs:2127; web/obeya.rs:767; queue/src/release.rs:~985, :~1005, :880-890; skills/millwright/adapters/tehas/parks.md:189 |
| Close a change | C | workshop/src/milestones.rs:2115; github.rs:2155 |
| Merge at a head | C | workshop/src/milestones.rs:2133; github.rs:2196; web/obeya.rs:767 |
| Checks at a commit | C | millwright/src/main.rs:493; github.rs:728; skills/millwright/adapters/tehas/parks.md:192 |
| Merged since | C | github-client/src/lib.rs:984; engineer/src/finder.rs:68; main.rs:103; millwright/src/release.rs:703; github.rs:1068, :1269 |
| Merged change for scoring | C | engineer/src/scoring.rs:277; main.rs:110, :126; record.rs:68 |
| Default head and files | C | workshop/src/milestones.rs:1271; github.rs:1932; queue/src/milestone.rs:460-513; millwright/src/github.rs:537 |
| Bump branch and change | C | workshop/src/milestones.rs:1296; github.rs:1609, :1989; fleet/src/pull_request.rs:124, :160; push.rs:372, :494 |
| Tags | C | queue/src/milestone.rs:124-180, :236, :413; workshop/src/milestones.rs:820, :1124, :1588; github.rs:1759; web/obeya.rs:710; millwright/src/release.rs:658; github.rs:520, :1196 |
| Create a tag | C | workshop/src/milestones.rs:835; github.rs:2221 |
| Resolve a tag | C | industry/src/host/skill_repos.rs:75, :120; xtask/src/lib.rs:592-601 |
| Releases and files | C | github-client/src/releases.rs:40, :73, :94; industry/src/github.rs:146, :164, :188; host/upgrade.rs:205, :266; create.rs:2944, :2958; obeya.rs:475; fleet/src/releases.rs:110, :121; millwright/src/release.rs:698, :702; deploy/install:111, :118; .github/workflows/release.yml:164-183 |
| Source archive | C | github-client/src/repo.rs:77; industry/src/github.rs:232; host/skill_repos.rs:128 |
| Repository facts | C | github-client/src/anonymous.rs:255; concierge/src/reach.rs:209, :233; keeper.rs:74; industry/src/github.rs:71; concierge.rs:436, :457, :628; millwright/src/file_issue.rs:445 |
| Git transport | C | wizard/src/checkout.rs:111, :136, :157, :186; industry/src/workshop.rs:634, :646, :662, :776; host/settings_phase.rs:122, :160; create.rs:2653; skills/millwright-audit/patrol.md:46-49 (removed in #1776) |
| App JWT and login | I | github-client/src/lib.rs:426, :533; github-app/src/lib.rs:152, :200; industry/src/github.rs:86; reviews.rs:503; workshop/src/main.rs:748; engineer/src/main.rs:363, :599 |
| Installation and mint | I | github-client/src/lib.rs:436, :447, :468, :552; industry/src/github.rs:36, :48, :62, :78; millwright.rs:79; workshop.rs:1753; workshop/src/watch.rs:586; github.rs:2732; wizard_api.rs:239; engineer/src/main.rs:129, :253, :588; deploy/install:64-82 |
| Person sign-in | I | workshop/src/auth.rs:388, :584, :593, :893; web.rs:1727, :1735; github.rs:891, :929; wizard/src/workshop.rs:133, :144, :166 |
| Ambient `gh` token | I | millwright/src/github.rs:324, :367, :629; industry/src/github.rs:135; fleet/src/github.rs:25; push.rs:151, :322 |
| App setup | I | industry/src/host/github_setup.rs:293, :388, :417, :531, :580, :594, :689 |
