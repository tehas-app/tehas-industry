# Spec: millwright chat

> **Note, 2026-11-10.** Superseded where it gives the millwright a user token or an app identity of its own. The chat millwright acts as the industry's one GitHub App with a token scoped to the factory's repositories (`docs/specs/2026-11-10-one-github-app.md`).
>
> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

**Status**: Draft 2026-10-29, for the owner's review. Builds on
`docs/specs/2026-10-17-industry.md` ("Millwright") and the millwright skills
in `skills/`.

## Purpose

Millwright has run by hand so far: the owner opens a Claude session, loads
the `millwright` skill and keeps it watching a factory. That works. This spec
makes it run on its own, in a container next to the factories, and puts it
behind a chat page that an industry's administrator opens in a browser. The
administrator sees what millwright is doing, in the same words a manual
session reports, and talks to it: answers what it asks, and steers it ("prioritize
epic 123").

The first deployment is one operator's industry with a single factory.
The names of that installation are kept in its own settings repository.

Millwright is industry's value on top of tehas and stays private. Everything
here lives in tehas-industry. tehas gets one proposal: a few more read-only
tools on its MCP server (below), which say nothing about millwright.

## Decided by the owner, 2026-10-29

- **Always on.** The session never ends. It keeps watching through a
  factory's upgrade, so the administrator sees the drain, the wait and the
  return.
- **One session per factory**, each a conversation with millwright about
  that factory.
- **One console on screen at a time.** Factories are tabs; a tab switches
  the console.
- **A chat page, not a terminal.** It looks like an ordinary chat. Tool
  calls, command output and other machinery are hidden.
- **The beesknees26 look.**
- **Chat on the left, the factory's queue on the right**: a priority strip,
  epics and bugs and chores side by side, sorted by dragging or through the
  chat (below, "The queue"). Sorting only.
- **Epics go first** on a single lane; with more lanes, one is kept for
  bugs and chores. A whole epic in the priority strip takes every lane.
- **At `chat.<domain>`**, reached from a tehas-industry landing page, which does
  not exist yet.
- **One administrator, no login,** for development. The tailnet is the only
  gate.
- **pi-rukas is the harness**, on industry's own models through the gateway.
- **Industry's endpoints, not new paths**: the factory's own read-only MCP
  server to read a factory, industry for the few commands that change one,
  `industry status` for the landing page. What the MCP server lacks is
  proposed in tehas as new MCP tools.
- **Approvals go through GitHub.** What needs a person (a `tehas:ready`
  outside the grant, a merge, a reserved issue) millwright asks for in the
  chat with a link to the issue or pull request, and the administrator does
  it on GitHub. GitHub's login is then the proof of who approved, and the
  chat needs none.
- **The container runs the pass, the watch and shape.** Diagnose runs read
  only. Release stays in the owner's manual sessions. Since #181 the
  container also runs improve's review and triage's phase 1 on their own
  intervals ("The schedule"). Eras stay in the owner's ssh sessions until
  tehas's `factory_sessions` carries the agent image.
- **A system prompt that forbids destructive actions.**
- **Short and plain in the chat.** Millwright talks to the administrator
  in a few plain sentences, not in the terms of the factory's automation
  (step names, park kinds, markers, scripts). The chat's system prompt sets
  this voice; the skill's own notes and reports keep their terms for the
  memory and the transcript. Its manner is that of a friendly customer
  service assistant: warm, polite and calm, never funny or comedic.
  Decided 2026-10-29.
- **Labels and pull requests are millwright's to change**: labels,
  comments, titles, descriptions. Not their code (below, "Safety").
- **Millwright never develops.** It writes no product code, commits no fix
  and runs no build of its own. Code is the factory's work; when a fix needs
  code, millwright reshapes the issue and queues it.
- **Its own GitHub App**, not the factory's. tehas refuses the factory's bot
  as `TEHAS_MILLWRIGHT_LOGIN` (tehas `host/docs/tools.md`: "never the bot
  and never one of `TEHAS_ALLOWED_LABELERS`"), so the factory would ignore
  millwright's labels. Under tehas's millwright grant its own login may hold
  work with `tehas:blocked`, give `tehas:ready` within
  the grant and answer some planning questions (tehas
  `host/docs/operating.md`, "The millwright's grant"). That is all
  "prioritize epic 123" needs.

## What the administrator sees

### The landing page

The landing page is industry's front page. It shows what `industry status`
already knows, nothing computed anew: the pools and their ceilings, each
factory with its tag, priority, allowance and why it is held. Each factory
links to its dashboard (`<project>.<domain>`) and to its tab in chat.

### The chat page

A row of tabs, one per factory. Below it, the factory's conversation on the
left and its queue on the right (below, "The queue"). The tab remembers the
last factory open (browser storage, a convenience only). The layout was
seen and agreed as a mockup on 2026-10-29,
`docs/specs/2026-10-29-millwright-chat/mockup.html` (made-up data).

The conversation holds three kinds of line:

| Kind | Looks like | Comes from |
| --- | --- | --- |
| Millwright | a message from millwright | the model's reply text |
| The administrator | a message from the administrator | the box at the bottom |
| The factory | a small, quiet note in the stream: "2 pull requests read, no conflicts" | an event millwright was handed |

When a turn that used tools ends, one quiet line says what millwright
looked at ("Millwright read #943"). It is kept with the turn, so it says what
was done, not what is being done. Tool calls, their arguments and output,
thinking, and the pass's prompt are not shown. They stay in the transcript on
disk for whoever debugs it, with the secrets the chat knows taken out
("What it holds").

While a person's message has no answer yet, "Millwright is thinking" shows
under the conversation. The page works it out from the lines alone: a
message from a person starts it, and a reply, a question, a turn's working
line, or a note that millwright could not take the message or stopped ends
it. A restart does not end it, since the message goes to the next pi. It
says nothing about passes millwright runs on its own.

Every message shows when it was said, as a link to it, with a button that
copies that link. A link is the chat page's address with `#<factory>/<seq>`:
it opens that factory's tab with the line marked and in view, and the lines
conversation is read from a few lines before it, however old it is. `#<factory>`
alone opens the tab at its end, as before.

A factory note shows only when millwright says something about it, or when
it is one of the kinds the skill's watch already calls worth acting on.
Events that need nothing, which today get "nothing to act on", are folded
into one line that counts them ("6 events, nothing to act on").

The dispatcher writes the same `skip` and `holding` lines on every poll, and
an event handed to millwright starts a turn. So a routine line (`skip`, `wait`,
`drop`, `tidy`, `refresh` or `warn`) reaches millwright once, and again when
its text changes or it comes back after 30 minutes away. `start`, `done`,
`error`, a line that says `failed` and any kind the chat does not know always
reach it. A turn with nothing to say, an event or a pass, replies with one
agreed word, and the chat shows no reply for it.

Millwright works all the time and speaks when it is worth a person's
attention. A pass or an event gets a reply only when it is urgent or
noteworthy: the factory is down, work waits on a person, a slot idles that
only a person can fill, or work could be lost. The rest goes into an hourly
report, which the pacer asks for an hour after the chat starts and each hour
after that. A report with nothing to tell is not shown. A person's message
always gets an answer at once.

When millwright asks something of a person ("you need to rotate the MAIN and
FLEET model keys"), the message is marked as a question and the tab shows a
dot until the administrator replies. When the answer is an action on
GitHub, the message carries a button that opens the issue or pull request
in a new tab, and millwright notices the label or merge from GitHub on its
next look. Saying "yes" in the chat does not approve anything.

A reload, a second browser, or a reconnect after the service restarts shows
the conversation as it was. The page follows new lines as they come
(server-sent events or a WebSocket, the builder's call).

### Shared, with one person at the controls

The chat is not a personal one. Everyone who opens a factory's tab sees the
same conversation and the same queue, live, and the top of the chat says
how many are there ("2 people here"). Decided by the owner, 2026-10-29.

Only one of them is at the controls of a factory at a time: they can type to
millwright and drag the queue. Everyone else reads; the box and the drag
handles are greyed, with a button **Take control**. Pressing it first warns:
"Someone else is using this chat. If you take control, you'll both be
acting on the same factory, which can be confusing." On confirming, control
moves, the one who had it becomes a reader, and the chat says so to everyone
("Viewer 2 took control").

Without a login a person is a browser window, named in turn "Viewer 1",
"Viewer 2" and so on; with the login later, their GitHub name. Control is
per factory *(builder's call)*. It is free when no one has it, or when the
window that had it has been gone for a minute *(builder's call)*; then the
first to type or drag takes it without the warning. The server holds who has
control and refuses a message or a move from anyone else.

**Who may act** (#1154, before rc.1). A message, taking control, pressing a
wait and moving the queue are acts on the factory: the message goes to an
agent that holds the factory's credentials, as the administrator's word. Each
of `POST /api/<factory>/say`, `control`, `waits` and `queue` needs:

- a live session cookie of the chat site, from the GitHub sign-in;
- whose login is one of the factory's allowed labellers,
  `TEHAS_ALLOWED_LABELERS` in its `instance.env` (compared without case);
- and, as before, an `X-Viewer` header naming the window.

No session answers 401. A session of any other GitHub account answers 403,
with a message that names `TEHAS_ALLOWED_LABELERS` as the fix, and nothing
reaches the agent or the store. `X-Viewer` names a window, never a person: it
says who is at the controls among the people who may act, and grants
nothing. An administrator's line keeps the login of who sent it. Reading the
chat, its lines, queue, waits and stream, still needs only a session.
millwright's own move through `industry-workshop queue`, with no `X-Viewer`
and from the loopback only, is not a person and is taken as before. Since 2.3
a workshop that systemd hands the agent's socket takes that move there alone
(docs/contract.md, "The queue command asks on a socket of its own").

The look is beesknees26: ink and muted green on a near-white ground, white
panels with soft shadows, IBM Plex, no motion. Its tokens are copied from
tehas's theme file into tehas-industry, with a note naming the tehas version
they came from, so the page does not depend on tehas at run time. Usable at
phone width.

### The queue

GitHub has few tools for ordering work. The queue is industry's own order of
a factory's work, which the administrator drags and millwright changes on
request. It only sorts: nothing is created, closed, approved or labelled
here.

Three regions:

| Region | Holds | Sorted |
| --- | --- | --- |
| Priority, a strip on top | issues or whole epics dropped there | in the order dropped |
| Epics | the factory's open epics | by dragging; an epic's parts keep the order its chain gives them |
| Bugs and chores | open issues in no epic | by dragging |

Each item shows its state: running, can start, waits (and on what), needs
a person's approval (with its GitHub link). Items that cannot start stay in
their place. A line above the columns says what goes next when a slot
frees.

**Working on now.** Above Priority, the issues that run now, each with its
epic if it has one. It is there to look at only: no grip, no drop, no
button. Nothing on the page stops a run part way, since that wastes the
work done so far (AGENTS rule 3 holds here too). A running issue is not
moved either: it leaves Bugs and chores while it runs, stays fixed in its
epic's parts, and the queue refuses to pin or move it, from the page or
from the chat.

Each row says how many tokens its issue has used, in and out, so a person
sees at a glance that work goes on. The figure is the gate's `by_issue`
from `usage --json`: the gateway's records of the last 8 days, added up by
factory and issue, read every 30 seconds. The events stream sends it as
`activity`, `{"issues": {"31": {"input": 1200, "output": 300}, "32": null}}`,
one key per issue running or being planned, this factory's rows only. Null
is "not known yet": no answer from the gate, or no record for the issue. The
row says so in words and never draws a 0, since a run that has not reported
is not a run that stalled. CPU is left out: a cycle runs in its factory's
container, and a host figure would be about something else.

**What starts next.** When a slot frees, in this order:

1. **A single issue in Priority** goes next. Once it starts it leaves the
   strip.
2. **An epic in Priority** takes every lane, the bugs lane included: all
   its parts that can start run side by side. Ordering returns to normal
   when it has nothing left to start, or when it is dragged out.
3. **One lane** (the factory's concurrency is 1): the top epic's next
   part that can start; a bug or chore only when no epic part can.
4. **More than one lane:** one lane is kept for the top bug or chore that
   can start; the rest go to epic parts, the top epic's first. When no bug
   or chore can start, its lane goes to an epic too, so no lane idles
   *(builder's call)*.
5. **An issue that others wait on** goes where the first of them stands,
   directly or through others, when that is before its own place. It does
   not pass an issue in Priority, and it does not take the lane kept for a
   bug or chore.

**How the factory follows it** (#1001). The rule gives the whole ranking:
every issue it would start, in order, without what the overlap hold and
blockers hold back. An epic's chain order ranks its parts and holds none
back (amended 2026-11-19, #1407). On every sync, and after every
change of order or state, the workshop sends it to the factory with `tehas
order set --issues <list> --only --reason "industry queue"`, through the
gate's `factory order <p>`. The dispatcher then starts the ranked ready
issues in that order, then refreshes, then other ready issues lowest number
first; with `--only` a ready issue not in the order waits. The order has no
expiry: the factory keeps it on disk until it is replaced or cleared, so it
survives a restart of the factory or of industry's host. Setting the same
order again changes nothing, so a sync sends it each time. When nothing
ranks because issues are held for an overlap, the sync sends the empty list
with `--only`, and those issues wait. When nothing ranks and nothing is held,
the queue has no opinion, and the sync clears the order instead: tehas never
reaches its epic rule for an issue the order holds, so an empty order would
hold a readied epic forever, no part of it would start, and the factory would
stay idle however long it waited. The rule is
a pure function with its own tests: the order, the items' states and the
lane count in, the ranking out. No network, clock or files inside it (as
AGENTS rule 4 asks of industry's priority decision). An issue needs its
`tehas:ready` still; the order never starts what a person has not approved.

Every factory industry manages has `start-order`: the lowest tehas it
manages is v1.0.0. A factory whose `tehas api --json` lacks the feature is
not managed, and the workshop's queue for it waits and says why. Before
#1029 such a factory got the `tehas:next` label on the first issues of the
ranking instead; that path is gone.

**Overlap hold** (#824). Industry holds overlapping work before it hands
it over. An issue that could start is left out of the ranking while one of
the paths it names meets a path named by an issue that is running or being
planned, or by one the rule ranked ahead of it; its place goes to the next
issue. An issue in review counts as running while a cycle works on it: the
issue carries `tehas:running` or its pull request `tehas:refreshing`, or
industry asked for a refresh of its pull request within the last 20
minutes and the factory took the ask (`refreshes` in `industry status
--json`). The factory's `--only` never holds a refresh, so these are the
places a refresh holds overlapping work: this hold keeps an issue out of
the order, and the loop asks no refresh for a pull request whose paths meet
an issue that runs or that the order lets start (#824). The queue's page
says beside "Next up" why each issue is held, and the workshop's log says it
once. An issue's paths
are its body's `[paths: ...]` list items, or its backticked paths when it
has no list (`queue::paths`, the reading `industry-millwright overlap`
uses too). An issue whose pull request a refresh is asked for or runs on
also has that pull request's changed files as paths, as the loop's hold
reads them; when they cannot all be read (more than 100, or the read
failed) it counts every path an issue names. A body that names no paths is
never held. With `--only` a held
issue waits on the factory.

**One signal** (#822, #1001). The start order sent with `tehas order set`
is the only thing industry gives the factory to order by. Industry writes no
ordering label, and sets no Priority field and no other field that ranks
work. The order a factory starts work in is the order the rule above chose.
tehas v0.29.0 dropped its own ordering by the `tehas:urgent` and
`tehas:next` labels, a Priority field and its low gate.

**Epics** (#825). Epics are industry's. An epic is an open issue with
sub-issues or the label `epic`. It is never in the start order: only its parts
start, ranked in its chain order, each when its own state says it can. The
chain order is never a wait: a part that needs an earlier part's merged
code carries a blocked marker that names it, with the reason, and only then
waits (amended 2026-11-19, #1407; `2026-11-05-ticket-state.md`,
"Relationships"). Industry
also writes the label. On each sync it puts `epic` on an open issue whose
title starts with an epic marker (`Epic:`, `[Epic]`, `(epic)`, any case;
`queue::epic`), and reads that issue as an epic in the same sync, so none
of its parts starts on its own first. Industry never takes the label off,
so any removal is a person's and is final: an issue whose timeline shows
the label taken off is not labelled again, nor is one whose label history
the read may have cut. The factory's own epic label, its check that never
starts an epic and its epics panel can then go in tehas. Until the factory
starts only what industry marks, its check stays the guard against a
`tehas:ready` on an epic itself.

**Chat and queue in step.** A request in the chat ("prioritize epic 123",
"put #212 first") changes the queue, and the page shows it at once. A drag
in the page posts a note in that factory's chat ("You moved #456 to
Priority") and is handed to millwright as an event, so it knows on its
next turn. Both go through the same change to the stored order.

**Where it is kept.** In `industry-chat`'s state, one order per factory.
Epics and their parts come from GitHub as `factory chain` reads them. An
issue that closes leaves the queue; a new open issue appears at the bottom
of its column. When a drag and a chat change race, the last one wins and
both are noted in the chat.

## How it runs

### The container

One Incus system container on the industry host, `millwright`, beside the
factories, made and brought up to date by an industry command (as `factory
create` does for a factory). It holds:

- `industry-chat`, a new binary from a new crate `crates/chat`: the web
  server, the pacer and the keeper of the sessions;
- pi with pi-rukas, at the version industry pins, and the millwright skills
  from this repository installed as pi skills;
- `industry-mcp`, the adapter's client of each factory's MCP server, and
  `industry-millwright`, the skill's verbs that hold logic (`factory
  overlap`), pushed in with `industry-chat`;
- `industry-chat relay`, a service of its own under the user `chat-relay`,
  which alone holds the gateway key ("Models");
- `gh`, `jq` 1.7 or later, `sqlite3`, and the skills' scripts;
- a persistent state directory: transcripts, the shift records
  (`shifts/<factory>.jsonl`), the skill's memory (`mw-mem`), the tickets
  index, and a read-only clone of the settings repository.

It survives an industry upgrade as a factory does: the binary and skills are
replaced, the state directory is kept, and the sessions resume from it.
`industry upgrade` runs `chat create` once its check passes, so the
container gets the new release without a second command.

### One pi session per factory

For each factory named in the settings, `industry-chat` runs one
`pi --mode rpc` process, with a system prompt (below) and the millwright
skill loaded for that factory (`MW_FACTORY=<name>`). It is the only
writer to that process's stdin. Four things send a message to it:

1. **The administrator**, from the chat box, as a `prompt`, or as a `steer`
   while a turn is running.
2. **The watch.** `industry-chat` follows the factory's events (the skill's
   `factory follow`) and hands each event to the session, as the Monitor did
   in a manual session. A `done` event, a run or planning turn that ended,
   is a turn of its own, sent as soon as no turn is running, so a stop is
   unstuck on arrival and not at the next pass. Other events that arrive
   during a turn are batched into the next message.
3. **The pass**, on its interval (below). Of the slower skills, shape runs
   when the pass calls for it, as today. Diagnose runs read only: it reads
   the factory's logs and failures over MCP and CI on GitHub, never checks
   out or builds anything, and files what it finds.
4. **The slower jobs**, each on its interval: the review of
   `millwright-improve`, and phase 1 of `millwright-triage`. The chat
   never pushes and its memory stays in the container, so the review
   opens no pull request. As the skill's section "In the chat" says, it
   puts each change worth making on one backlog item, "Skill review:
   <factory>", filed with `file-issue` or added to while it is open, where
   the owner's own review reads it. It marks no lesson `adopted`, and adds
   nothing the open item already says. Triage ends with its plan; phase 2
   waits for the owner. Eras are not scheduled: over MCP `factory eras`
   exits 69 until tehas's `factory_sessions` carries the agent image, so
   they stay in the owner's ssh sessions. Release is not installed in the
   container: it stays in the owner's manual sessions.

### The schedule

As the manual session on tehas-tehas ran it (2026-10-29/30):

| Job | Default | `millwright.env` | Falls due |
| --- | --- | --- | --- |
| The pass | 10 minutes | `MW_PASS_MINUTES`, 1 to 120 | that long after the last pass started |
| The improve review | 3 hours | `MW_IMPROVE_HOURS`, 1 to 168 | at each multiple of the interval, UTC |
| Triage, phase 1 | 24 hours | `MW_TRIAGE_HOURS`, 1 to 168 | the same; daily is at 00:00 UTC |

`MW_PASS_MINUTES` falls back to `[chat]`'s `pass_minutes`, which falls back
to 10. The slower jobs fall on the clock rather than after their last run,
so a restart of the chat does not put them off. They start counting when
the chat starts: what fell due before is not owed.

No two of these run at once. A job starts only when no turn is running,
no subagent report is owed, and nothing waits: the administrator's
messages go first, then each `done` on its own, then the other events. A
job that falls due during another turn waits for it to end and starts on
the next tick of the clock (every 30 seconds). When the pass and a slower
job are both due they take turns, so a long pass does not keep the slower
jobs waiting, and several slower jobs due together go in the order of the
table, and a pass that falls due goes between them. A quiet pass is one turn: it says nothing
in the chat, and nothing follows it until the next job or event.

A turn's events from pi (`message_update`, tool starts and ends, the
`pi-rukas-jobs` status) are turned into the lines above and written to the
transcript, all but the streaming records `message_update` and
`tool_execution_update`: the records at their end hold the same text whole,
and a secret cut short by streaming cannot be found. A turn that dispatched subagents is not over until
`pi-rukas-jobs` reads `"0"` and the report has been read.

A pi process that exits is started again with the transcript's recent
history summarised into its first prompt, and a quiet note in the chat says
so. A stop within a minute of a restart waits a minute for the next one. Five
restarts within an hour stops the session and shows that in its tab (fail
closed, AGENTS rule 2).

Besides that, the agent works in shifts: every `shift_hours`, or sooner once
the context reaches `shift_context_tokens`, it writes a handover and a fresh
pi takes over, unseen in the chat. A planned change is not a restart and does
not count toward the five. See `2026-10-30-chat-shifts.md`.

### Reaching a factory

Through the factory's own endpoints, never its files (AGENTS rule 1).

**Reading: the factory's MCP server.** tehas runs a read-only MCP server
on each factory (`tehasbot mcp serve`, on with `TEHAS_MCP=1`; tehas
`host/docs/mcp-server.md`), behind bearer keys, logs masked. Industry
switches it on for each factory in `[chat]` (see "Settings"). Its tools
already give status, issues, endings, a running cycle's console, the
ten-day report, sessions, logs, failures and one issue's story. The skill's
tehas adapter gets an MCP way in beside its SSH one, chosen by a setting in
the local file; the manual sessions keep SSH. The chat container reaches
each factory's MCP port and nothing else of the factory's machine.

The adapter's verbs that today read the factory's files over SSH have no
MCP tool yet. A proposal in the tehas repository asks for them as
read-only MCP tools:

| Verb | Proposed tool | What it answers |
| --- | --- | --- |
| `follow` | `factory_events` | events since a cursor, polled; the watch |
| `decisions` | `factory_decisions` | the dispatcher's last decisions (start, skip, wait) |
| `park-evidence` | `factory_park` | why an issue's last run stopped: the step, the failing checks |
| `eras` | (from `factory_sessions`, if it carries the agent version) | outcomes per agent version |

Until a tool exists, its verb is not available in the chat, and
millwright says so when it would have used it. The first deployment waits
for `factory_events` at least, since the watch is most of what the page
shows. `history` and `status` map to tools that exist; `chain` and `overlap`
read only GitHub.

**Changing: industry.** Two factory commands change state, both only on
the administrator's request in the chat: drain and its undoing. The
container reaches them over SSH to the host, as a dedicated user,
`industry-gate`, whose `authorized_keys` forces one command, `industry
millwright-gate`, run as `industry` through a sudoers rule that allows that
command line and nothing else. `industry` itself keeps `nologin`: it is in
`incus-admin`, which is root on the host, and sshd runs a forced command
through the user's login shell. The gate
allows `industry status --json`, `usage --json` and `live --json`, which feed
the landing page (`usage --json` keeps the token totals in `usage.db` and
changes nothing else, spec `2026-11-01-token-dashboard.md`; `live --json`
prints the gateway's last seconds once a second and changes nothing, spec
`2026-11-03-live-token-line.md`), `industry factory drain <project>` and `industry factory undrain
<project>`, `factory hold <project>`, which prints the factory's hold note
(`held` and the note, or `not held`), `factory api <project>`, which reads the factory's `tehas api
--json`, and `factory disk <project> [--full]` and `factory clean
<project> [--dry-run]`, which read the factory's disk and run its own
cleaner as its user, and `factory order <project>`, `factory order
<project> clear` and `factory order <project> --issues <list> --only`, which
read, clear and set the factory's start order (the sync sets it, and clears it
when its queue has nothing to say) (the gate adds the reason
`industry queue` itself, and no expiry), for factories in `[chat]`, and
nothing else. A drain
started from the chat is shown in the factory's tab until it is undone.

GitHub is reached directly with the millwright App's token: `gh` with
`GH_TOKEN` in the process's environment, never on a command line or in a
log (rule 5). `industry-chat` mints the installation token from the App's
key and renews it before it expires.

**A finished cycle: the factory opens the pull request.** A cycle can
finish its change and stop on a failure outside it. An SSH session took
such a cycle over with `factory takeover`, which read the kept workspace,
until every tehas industry supports could finish it itself (#827); the
chat has no SSH and does not develop. Owner's decision, 2026-10-30:
the factory opens the pull request, and the App's permissions stay as they
are. From tehas v0.25.1, a factory whose `tehas api --json` lists the
feature `finish` takes an ask on the issue: a comment whose first line is
`<!-- tehas:millwright issue=<n> action=finish -->`, the reason after it,
then the label `tehas:finish` from the same login within ten minutes. The
poll runs `tehas-cycle finish`, which pushes the kept workspace's commits
to a new branch and opens a draft pull request whose body carries the
reason, then answers on the issue with the draft's link or why not (tehas
`host/docs/api.md`, "The finish ask"). The millwright may ask within the
grant's rules, the same as for a retry. The chat asks only on a factory
whose features it read through the gate's `factory api` and that lists
`finish`, and only when the failure is outside the change by the skill's
rule; what it cannot check without running the tests itself goes to the
administrator instead. The label is made by `tehas labels` on the factory's
repository, which the owner runs. The skill's tehas adapter, "Asking the
factory to finish", has the steps.

A change between factories (a factory's `priority` in `factory.toml`) stays
a pull request to the settings repository. Millwright may open it; a person
merges it (rule 6).

### Models

pi uses industry's gateway with a key of its own, the gateway key that PR #50
named for millwright. The model is set in industry's settings, with
industry's defaults (memory: industry owns tokens and models).

pi never holds that key. Anything in pi's environment can be printed by its
bash tool, read by its read tool, and stays in `/proc/<pid>/environ` for as
long as pi runs, whatever pi does to its environment afterwards. Runs on real
models printed it with `env` on their first pass, so a rule in the prompt does
not hold it either. Anything pi's user can read, pi's tools can read too.

So `industry-chat relay` runs in the container as `chat-relay`, a user with
no shell, with the key in `/var/lib/industry-chat-relay/gateway-key`, in a
directory of mode 700. It listens on loopback only. pi's `models.json` points
every provider at it, with the word `relay` as `apiKey`, which pi needs to
call a provider at all. The relay replaces the `Authorization` header with the
key and streams the rest both ways, to the one gateway its unit names. pi can
still spend tokens through the relay, as it could with the key. It cannot take
the key anywhere else, and it cannot read the file or the relay's process.

The relay stops with 78 on a key that is missing, malformed or open to others,
on a gateway that is not an http(s) URL without a user or a query, and on an
address that is not loopback. `industry-chat serve` stops with 78 if the
gateway key is in its secrets directory, where pi could read it. `industry
chat create` deletes the file an earlier release left there. Transcripts
written before the relay can hold the key, so an install upgrading to it
rotates the key.

## Safety

Three layers, so no single one has to hold:

1. **The system prompt.** Millwright never stops a running cycle (rule 3:
   drain and wait), never merges, never force-pushes, never closes or
   deletes an issue, branch or pull request, never edits a factory's files
   or settings on the host, never reads or prints a secret, and never
   develops: no product code, no fix commits, no builds of its own. It
   keeps to `MW_RESERVED` exactly. When unsure, it asks the administrator in
   the chat and waits.
2. **What it holds.** The App has no Administration permission and no
   Contents write on a factory's repository, so it cannot push code even if
   the prompt fails *(builder's call: bringing a pull request up to date is
   the factory refresh's work, and the skill never pushes to a run's
   branch)*. A finished cycle's pull request does not change that: the
   factory pushes it, on the chat's ask ("Reaching a factory"). The MCP keys read only. The gate allows only `status --json`,
   `usage --json`, `live --json`, drain, undrain, a read of the factory's hold note, API and disk and a run of its
   own cleaner. The container has no factory's credentials and no
   deploy key that can write. pi holds no gateway key ("Models"), and its
   environment holds no secret at all. The MCP key, the App's token and the
   gate's key are files its user can read, because its tools need them, and
   the App's private key sits beside them. The first three are limited as
   above. The second layer for all of them is that `industry-chat` takes every
   secret it knows out of the transcript, the stored lines, the shift records
   and the handover, as they stand and as JSON writes them, each line of a private key alone. That catches a
   command that prints one. It does not keep the value from the model, and a
   value that was encoded or cut is not found.
3. **What GitHub enforces.** Branch protection on each factory's default
   branch refuses a direct push and a merge without review.

## Settings

In industry's settings repository:

- `industry.toml` gets a `[chat]` table: the listen address, the factories
  with a session, `pass_minutes`, the App's id and installation (not
  secrets). A factory named there must exist under `factories/`. Missing or
  malformed stops `industry-chat` before it starts any session (rule 2).
  `shift_hours` and `shift_context_tokens` are in
  `2026-10-30-chat-shifts.md`, "Settings".
- Each such factory gets `factories/<project>/millwright.env` and
  `millwright.md`, as `hosts/tehas-tehas/` has today. Its
  `millwright.env` may set the schedule (above): `MW_PASS_MINUTES`,
  `MW_IMPROVE_HOURS` and `MW_TRIAGE_HOURS`, `MW_PASS_MAX_AGE` for the
  liveness check (`2026-11-06-liveness.md`), and `MW_COMMAND_TIMEOUT`, the
  seconds one shell command of the session may run (600 when unset, 10 to
  3600). pi runs its commands with `industry-workshop -c`, named as
  `shellPath` in pi's settings before each start: it kills a command past
  that bound with everything it started. When a pi stops, whatever it left
  running is killed, and a run open longer than `MW_PASS_MAX_AGE` is ended
  with pi's `abort`. `industry settings check`
  refuses a value that is not a whole number in range, and so does
  `industry-chat` before it starts any session (exit 78).
- The App's key, the gateway key and each factory's MCP key are industry
  secrets on the host, handed to the container as files of mode 600: the
  gateway key to the relay's directory, the others to the chat's state.
- Industry switches on the MCP server of each factory in `[chat]`.
  `industry init` generates the factory's key, `INDUSTRY_MCP_KEY_<PROJECT>`,
  in industry's secrets, as it generates the gateway keys. `industry
  factory create` writes `TEHAS_MCP=1` and `TEHAS_MCP_KEYS` with that key
  into the factory's `~/.config/tehas/env`, where tehas reads them, with the
  factory's other tokens, and enables and restarts `tehas-mcp.service` as
  the factory's user (tehas `host/docs/mcp-server.md`, "Switching it on").
  The chat reads with the same secret. A factory in `[chat]` without a key
  of at least 32 characters of `A-Za-z0-9_-` is refused before its machine
  is touched.
- The settings check refuses `TEHAS_MCP` in a `[chat]` factory's
  `instance.env`, and `TEHAS_MCP_KEYS` in any factory's: industry sets them,
  and `instance.env` is in a repository.

### What the grant lets it do

Millwright acts as its own App login under tehas's grant. Its
`tehas:ready` restarts an issue only when a person approved an earlier
cycle of it, the body is the one approved, and it has started fewer than
`TEHAS_MILLWRIGHT_MAX_RETRIES` cycles. It orders the queue through
`scripts/queue` (the workshop sends the order), holds work with
`tehas:blocked`, changes an issue through the grant's
change marker, and answer some planning questions. Anything else that
starts work (a new or reshaped issue's first `tehas:ready`, a `tehas:plan`)
is a person's: millwright prepares it, then asks in the chat with the link.
The skill's tehas adapter learns this as a grant mode, set by the chat's
local settings.

The chat's `tehas:ready` stays under the grant on every factory, also one
whose `tehas api` lists `host-start`: the chat has no `tehas start` of its
own, and on such a factory the grant is still the only check that does not
rest on the model. Industry's batch run starts from the host there instead
(tehas-industry#819, `2026-10-17-industry.md`, "Split between tehas and
industry"). A gated `factory start` for the chat waits on industry checking
the feed and the retries itself before it runs one.

With `TEHAS_MILLWRIGHT_FEED=1` in a factory's `instance.env` (tehas v0.18.0
on), the chat passes `MW_FEED=1` from the settings repository's copy, and
`0` when that file sets anything else or cannot be read. Then millwright
also gives the first `tehas:ready` to an issue a person wrote, clear enough
to run as it is, untouched, at most `TEHAS_MILLWRIGHT_MAX_FEEDS` such cycles
at once. The cycle after it is a person's.

`MW_FEED` is read once, when pi starts, and a session's handover, notes and
lessons carry rules from shift to shift. So each pass's prompt also carries
the feed as `instance.env` holds it then, with the setting and the file it
came from, and that reading wins over any older copy (#408).

### Who owns a factory

The chat session is the only millwright on a factory in `[chat]`. A manual
session does not run on it at the same time *(builder's call)*. the factory's
memory starts empty: no millwright has run there.

## The name

On the first installation the names are a tailnet split-DNS zone, answered by
the bridge's dnsmasq, with Caddy on the host choosing by the second label
from the right. `industry init` writes that Caddy file, from
`crates/industry/src/host/names.rs`. With `[chat]` set it adds three things
there. `chat.<domain>` goes to the chat container, `millwright`, on the port
of `[chat] listen`. The landing page is at `industry.<domain>`, served by the
same binary, so that name goes to the container too. Each factory named in
`[chat]` gets a site of its own: `/mcp` to the factory's port 8082, with the
64 KB body limit tehas's `host/docs/mcp-server.md` gives ("Switching it on",
step 4), and everything else to its dashboard, as before. An exact name wins
over Caddy's wildcards, so `chat` and `industry` are names no factory may
take, and `industry settings check` refuses a factory called either.

## First deployment

0. The tehas proposal for `factory_events` (and the other tools) is
   accepted and released, and the factory's `tag` moves to that release.
1. The owner makes a GitHub App for millwright in the operator's
   organisation and installs it on the factory's repository, on its backlog
   if `MW_BACKLOG` names one, and on the settings repository. Permissions:
   Issues and Pull requests read and write, Metadata read; Contents read on
   the factory's repository, Contents write on the settings repository only (for priority pull requests); no
   Administration.
2. The owner stores the App's key on the host as an industry secret.
   No one makes the factory's MCP key: `industry init` generates it once
   `[chat]` names the factory (step 3).
3. A pull request to the settings repository adds `[chat]`,
   `factories/<project>/millwright.env` and `millwright.md`, and
   `TEHAS_MILLWRIGHT_LOGIN=<app-slug>[bot]` in the factory's
   `instance.env`. Not `TEHAS_MCP`: industry sets it.
4. After the merge, `industry init` generates the MCP key and `industry
   factory create <project>` gives the factory the login and switches its
   MCP server on with that key; the chat container is made; the machine
   repository's pull request adds the two names.
5. Check: the landing page lists the factory; `chat.<domain>` shows its
   tab with events arriving; "how is epic N doing" is answered from `chain`.

## Non-goals, for now

- A login, or more than one administrator. Later, through the front's
  GitHub login, as for the dashboards.
- Factories industry does not run (attach mode, tehas-tehas).
- The Kubernetes backend.
- Any change in tehas beyond the MCP tools proposal.
- Approving in the chat. GitHub is where a person approves.
- Release in the container, and improve's pull request: the chat never
  pushes.
- Eras in the container, until tehas's `factory_sessions` carries the
  agent image.
- Retiring the hourly `industry millwright` from PR #50. It stays as it is,
  not enabled.

## Anti-goals

- Millwright writing code, in any repository, for any reason.
- Stopping a running cycle to make room.
- A page that reads like a log: tool calls and raw output on screen.
- Millwright's prompts, skills or service landing in tehas.

## The front end: now and next

Discussed with the owner on 2026-10-29.

**Now, for the prototype:** plain HTML, CSS and JavaScript, embedded in the
binary, no framework and no build step, as the plan's Tasks 12 and 13 say.

**Next, once the prototype runs:** htmx 4 (released 2026-08-28; it sends
with `fetch`, and its SSE extension, `hx-sse:connect`, is separate from core
and rebuilt for 4), SortableJS for the queue's dragging, and `maud` for the
server's HTML. Every file pinned to an exact version and embedded; the
newest 4.0.x patch, read from the htmx 4 docs and not from 2.x examples.
Why: the chat's state is shared and lives on the server, so the server
rendering the HTML keeps every viewer on one truth, puts the display logic
in Rust, escapes by default, and makes a future dashboard panel one route
returning a fragment. It changes Tasks 12 and 13 only.

**Considered and not chosen:**

- Alpine.js. It keeps state in each browser, which a shared chat would
  then have to keep in step. It may come later for one panel that needs
  state only in the browser.
- askama in place of `maud`. Also checked when it compiles and escaping by
  default, with templates in files; `maud` fits small fragments that live
  beside the Rust code. Either would do.
- htmx on tehas's own pages. They are static files under Caddy, read-only,
  drawn from `/live/` JSON by pure, tested view functions, and tehas is a
  separate product. Nothing to gain there.

**For either:** beesknees26 says no motion, so no view transitions or swap
animations. Reuse the panel, card and pill rules of tehas's
`host/fun/business.css` beside the tokens, so the chat looks of a piece
with the factory's dashboard.

## Left to the builder

- Server-sent events or a WebSocket; the page's framework, if any.
- The transcript's format and how it is cut into lines for the page.
- How events are folded and which are shown, starting from the skill's
  `references/monitoring.md`.
- How the restart summary is made.
- The pass interval's default, if 10 minutes proves wrong.
