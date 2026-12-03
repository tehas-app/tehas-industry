# The ticket wizard

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

Date: 2026-11-06. Status: draft for the owner's review. Mockup:
`docs/specs/2026-11-06-ticket-wizard/mockup.html` (one state at a time, with
a switcher).

Calls marked *(my call)* are the author's, made without the owner. The rest
follows from what the owner said on 2026-11-06 or from what was checked.

## Why

People who are not developers have no easy, interactive way to ask a factory
for work. Today it takes a GitHub issue, then a plan, then feedback in GitHub
comments (owner: "a ticket + plan + feedback via github is not good"). The
ticket wizard is a guided chat on a factory's dashboard. It asks whether this
is a feature or a bug, works out which part of the project it touches, helps
the person shape a ticket, files it when they press, and then hands them to
the ticket's page, where the plan is read and agreed in the same
conversation.

## Decided by the owner, 2026-11-06

- It asks first: feature or bug. Then it moves forward as a brainstorm.
- It identifies existing features and components of the project. The team's
  memory (`vipune`), the code and the docs help it do that.
- It carries on past filing, through the plan (option B of the first mockup).
  After filing, it goes to the ticket page, which is where the plan is read
  and agreed.
- It is a chat with buttons (option A), not step-by-step screens.
- It is injected into the factory's page, so the project is implicit. It
  never asks which project.
- It must be easy to walk back: earlier steps can be changed, and a filed
  ticket can be withdrawn. The person must not be able to file a ticket by
  accident.
- It is not only clicking: an exit or abort is always clear.
- It never creates anything on GitHub in the background before the person
  says so.
- It serves factories on private repositories too (owner, 2026-11-06).
- It replaces the concierge's "shape a request" part. Visitors can move from
  the concierge's chat to the wizard when filing becomes relevant (owner,
  2026-11-06). See "The concierge".
- Drafts in progress are easy to return to on a later, separate visit, if
  the person keeps them. Each draft can be discarded, and there is a "Discard
  all" with a confirmation.

## Goals

- A person who has never written a ticket can get a good one filed in a few
  minutes, in their own words.
- The wizard names the existing part of the project an idea touches, and
  earlier team decisions about it, before the ticket is written.
- For a bug, it looks for an open ticket about the same thing and offers to
  go to that one instead of filing a new one *(my call)*.
- The filed ticket is good enough for a factory to plan or build from.
- No step is a trap: every earlier answer can be changed, every draft can be
  left, kept or thrown away, and a filed ticket can be withdrawn until work
  starts.

## Non-goals

- No change to tehas. It already shows panels (`tehas panel`, tehas v0.25.0,
  `host/docs/api.md`). Industry sets the panel through the factory API
  (AGENTS.md rule 1).
- It does not start work. Filing never applies `tehas:ready`, `tehas:plan` or
  `tehas:prototype` (removed in industry 2.0 with the Protolab,
  tehas#2826). Asking for a plan is a separate press on the ticket page,
  under the ticket state spec's rules.
- It does not replace the ticket page or duplicate it. Planning, plan
  questions, the logbook and the progress line stay there
  (`docs/specs/2026-11-05-ticket-state.md`).
- No anonymous use. The wizard is for signed-in people, like the rest of
  foreman.
- It does not write to `vipune`. Team decisions are recorded by people's own
  brainstorm sessions and by the millwright, as today *(my call)*.

## Anti-goals

Any of these makes it a failure even if it works:

- It is hard to walk back.
- It is only clicking, and the way out is not clear.
- It creates a GitHub issue, a comment or a label in the background, before
  the person presses "File it on GitHub".
- A person files a ticket by accident.

With Obeya on, the same anti-goals hold for Obeya's press, "File the
ticket" (see "With Obeya on").

## Where it lives

- **On the factory's dashboard, as a panel.** Industry runs
  `tehas panel set ticket --label "New ticket" --url <wizard URL>` as the
  factory's user, through the factory API, and `clear` when the wizard is
  turned off for that factory. The dashboard's menu then shows "New ticket",
  and pressing it opens the wizard in tehas's dock at the side, in a sandboxed
  frame.
- **The URL names the factory.** The wizard serves one factory per URL and
  scopes everything to it: whose memory, code and docs it reads, which
  repository it files to. The model never chooses a repository, as in the
  concierge's `Scope` today.
- **The panel URL is not on the dashboard's own host.** tehas refuses that,
  because the frame is given `allow-same-origin`.
- **A setting turns it on per factory** *(my call)*: `[foreman] wizard =
  true|false` with a per-factory override. Unset means off. A malformed value
  is refused and stops the command before it touches a factory (AGENTS.md
  rule 2).
- **`factory-api` gains the panel command.** Nothing in industry runs `tehas
  panel` yet. Adding it changes the public items of `factory-api`, so the pull
  request says it can break the the end-to-end repository run, and the end-to-end repository is updated in a
  pull request of its own (AGENTS.md, "End-to-end tests"). The samples under
  `crates/factory-api/tests/fixtures/tehas/` gain the panel's output.

### Sign-in inside a frame

The ticket state spec says "No page of foreman may be framed", because over
plain HTTP on the tailnet a session cookie is not sent to a frame on another
name, and at the time tehas had no panel command. The wizard needs that rule
changed for its own pages and for the ticket page as it is shown in the dock
(see "Order of work"). The rest of foreman stays unframeable, and foreman
keeps `frame-ancestors 'none'` everywhere else.

How the session reaches the frame *(my call, for the builder to confirm in a
browser)*:

- GitHub's sign-in page cannot be framed. A person not yet signed in sees a
  "Sign in" button in the dock that opens the landing site in a pop-up.
- The landing site's hand-off today (`/auth/pass`, `/auth/take` in
  `crates/foreman/src/auth.rs`) is a top-level redirect bound to a nonce
  cookie, and a frame on another name has its own cookie jar. So this needs
  new code: the pop-up passes the one-use code back to the frame with
  `postMessage`, checked against the frame's exact origin, and the frame binds
  it with a value it made and holds itself, not a cookie.
- The frame trades the code for a session it holds in memory and sends as a
  header, so it works over HTTP across names. Live updates use a `fetch`
  stream or polling with that header, because `EventSource` cannot send one.
- The session ends when the frame's page unloads or the landing site signs
  out. tehas keeps a closed dock's frame alive until the dashboard unloads,
  so closing the dock does not end it.
- The wizard's pages send `frame-ancestors` naming the factory's dashboard
  origin exactly, so no other page can frame them. The ticket page the dock
  moves to after filing (`?frame=1`, plan part 7, pull request #642) is shown
  in a frame nested inside the wizard's page, and a browser checks every
  ancestor. So that page sends `frame-ancestors` naming exactly two origins:
  the factory's dashboard origin and the wizard's origin. The dashboard's
  origin is the one the workshop uses, `settings::dashboard_origin` of `[workshop]
  url`, which `wizard create` writes into the wizard's config.

If the builder finds this cannot be made safe over HTTP, the fallback is that
"New ticket" opens the wizard in a new tab on the same name, with the factory
in the URL. The project is still implicit. The builder brings that back to
the owner rather than choosing it alone.

## What it is built from

- **Its own service, like the concierge** *(my call)*: a separate,
  unprivileged container, because it holds a checkout, `vipune` and model
  tools, and those should not sit beside foreman's App key and people's
  tokens. It never holds a person's GitHub token. Filing, withdrawing and
  changing a ticket go to foreman over its local RPC with the person's
  session, and foreman writes them to GitHub with the person's token, as it
  does for every other press.
- **The concierge's core** (`crates/concierge`): the tool loop, where the
  model has no shell and no write, the draft card (once the concierge's
  `propose_issue`, now the wizard's own) and the store. It was written for
  anonymous visitors, so its tools are narrower than the wizard needs. The
  wizard keeps its rule that what the model can do is limited by the tools it
  is given, not by its prompt.
- **Read-only tools added for the wizard:**
  - search the team's memory: `vipune search` for the factory's project, the
    same form the millwright brainstorm skill uses (`--no-hybrid --recency
    0.0 --limit 5 --no-touch --json`)
  - search the project's code and read a file, in a read-only checkout of the
    factory's repository that industry keeps for the wizard (not the
    factory's own files, AGENTS.md rule 1)
  - search and read the project's docs in the same checkout
  - list and read open and recently closed issues, for duplicates
- The model only proposes. Every write is a press by the person.

## The conversation

A chat with buttons, built like the ticket page's chat, so after filing the
same conversation carries on there. Typing always works, and the buttons are
only shortcuts. The mockup shows each state.

1. **Opening.** If the person has kept drafts for this factory, the wizard
   lists them first (see "Drafts"). Otherwise it greets them and asks: feature
   ("Something new or better") or bug ("Something is broken").
2. **Describe.** The person says what they want, or what went wrong, in their
   own words.
3. **Match.** The wizard searches the memory, code, docs and issues, and says
   in plain words what it found: "That sounds close to the Token use panel. It
   shows tokens per factory and per model today. The team decided on 2 Nov
   never to show a 0-token row there. Is this a change to that panel?" It
   offers buttons for what it found and "No, something new". For a bug, an
   open ticket about the same thing is offered first, as a link, "Go to issue
   #N instead": the service checks the number is an open issue of the
   repository, and the link opens its ticket page on the factory's site (on
   GitHub when there is none) in a tab of its own, so the draft stays.
4. **Shape.** It asks what is still missing, one question at a time, until a
   factory could build from the ticket. For a bug: what happened, what was
   expected, where, and since when *(my call)*. For a feature: who it is for,
   what it does, and what it does not do *(my call)*.
5. **Review.** "Review ticket" shows the exact title and text that will go on
   GitHub, and says who will see it (see "Private repositories"). The person changes it by telling the
   wizard. "Back to the talk" returns to the conversation.
6. **File.** "File it on GitHub" is a separate button, apart from the chat's
   other buttons. Only that press files. A typed "yes" never does.
7. **Hand-off.** The dock moves to the new ticket's page. Its chat opens with
   "Filed as #N. Nothing is being worked on yet." and offers "Ask for a
   plan", "Change it" and "Withdraw".

The wizard speaks of the project's parts by the names people see, never by
label names, as the ticket page does.

## Walking back

- Each of the person's earlier answers has a "change" link on its bubble.
  Typing a change ("actually it's a bug", "not the token panel") works the
  same. The wizard redoes only the steps that depend on that answer, and the
  draft follows.
- The draft is saved after every turn.
- **"Close" is always in the wizard's own header**, inside the frame. Pressing
  it says plainly "Nothing has been filed. Nothing goes to GitHub." and offers
  "Throw it away", "Keep it for later" and "Stay". tehas's dock has its own
  close, which only hides the dock and cannot tell the wizard. Hiding the dock
  that way keeps the draft, as "Keep it for later" does.
- After filing, "Withdraw" on the ticket page closes the issue as not
  planned, with a comment saying who withdrew it and the reason they gave,
  written with the person's own token. It is offered until production starts:
  while the ticket is new, held, queued or being planned between turns *(my
  call)*. It is not offered while a planning turn or a refresh runs (AGENTS.md
  rule 3), or once a cycle has started or a pull request exists. Then the
  person can hold the ticket or ask in the chat instead.
- It is shown to the person who filed the ticket and to anyone GitHub lets
  close it *(my call)*. foreman asks GitHub before showing it, so it never
  shows a button that will fail.
- "Change it" edits the filed issue's title or text from the ticket page's
  chat: the chat proposes the new text, the person sees it and presses
  "Save to GitHub", written with their own token, and the logbook shows the
  change. The same lock as the ticket page applies: not while a cycle, a
  planning turn or a refresh runs. Shown to the same people as Withdraw *(my
  call)*.
- Withdraw and "Change it" are additions to the ticket page spec.

## Nothing reaches GitHub before the press

- Until "File it on GitHub", the wizard writes only to industry's own store.
  It creates no issue (no draft, placeholder or hidden one), no comment and
  no label. The only calls to GitHub before that are reads.
- A test runs a whole conversation, closes it before filing, and checks that
  no write call was made to GitHub.
- Filing is written with the person's own token, so GitHub shows the issue as
  theirs, and tehas's allowed-labellers rule applies to them unchanged. The
  body starts with a line saying it was shaped with the ticket wizard
  *(my call)*.

## Drafts

- A draft is the conversation and the ticket text so far, per person and per
  factory, kept in industry's store. Nobody else sees it.
- A draft the person chose to keep (or one left by closing the tab without
  choosing) is shown on their next visit, newest first, with its title (or
  "not named yet"), feature or bug, and when it was last touched. Each has
  "Carry on" and "Discard".
- "Discard all" asks first: "Discard all 3 drafts? They were never filed, so
  nothing changes on GitHub. This can't be undone." with "Keep them" and
  "Discard all 3".
- "Start a new ticket" is always beside the list.
- A filed draft leaves the list: it is a ticket now, on its ticket page.
- Every ticket the review card showed is kept as the draft's ticket version,
  numbered from 1, with its time, so a person can see how a ticket was
  reached. The versions go with the draft when it is discarded or swept,
  and stay with a filed draft.
- Drafts untouched for 30 days are discarded on their own *(my call)*, and
  the list says so on a draft that is close to it.

## Plugin skills

A factory's people can grant a plugin's skills to the wizard (tehas's
`docs/specs/2026-11-21-plugins-v2-chats.md`). Each turn the wizard asks the
workshop for them (`GET /wizard/skills`) and appends one section per plugin
to its rules, headed "From the plugin <label> (<plugin> at <pin>)", before
the turn's own facts. The wizard's rules come first and win. The skills'
text is held to 8192 bytes; a skill past that is left out whole, never cut.
When the skills cannot be read, the turn runs without them.

A ticket proposed in a turn that held a skill is shaped: its version keeps
each skill as `<plugin>@<commit>:<id>` and the plugins' labels, and the
review card says "Shaped with <label>" in its head, above the whole text
that would be filed. A reply is plain text, so it has no live link either
way. Shaping is sticky in a draft: once a turn was shaped, with or without a
ticket (the draft keeps the labels of every shaped turn), a later turn
whose skills cannot be read is shaped too, since the shaped text is still in
its history. Its ticket keeps the skills and labels of the earlier versions,
or the label "a plugin" when none is known.

## Private repositories

- The wizard reads a private repository's code, docs and issues with a
  token of the workshop's App, which can already read it *(my call)*. The wizard
  never holds the App's key (owner, 2026-11-07). The workshop mints the token on
  the wizard's call (`POST /wizard/token {"factory"}`, behind the wizard's key
  and the same door as its other routes). The token is for that factory's
  one repository, taken from the workshop's own settings, and may only read:
  `contents`, `issues` and `metadata`, nothing else. It lasts as long as
  GitHub gives it, an hour.
- The call needs a person, not the key alone (#1311, before rc.1). It sends
  the wizard's key in `x-industry-wizard` and a frame session the workshop
  gave in `x-industry-session`, and the session's person must be able to read
  the repository on GitHub. Without the key, or without a live session, it
  is 401; a person who cannot read the repository gets 403. The workshop
  holds one token per factory and answers with it again until 10 minutes
  before it expires, and mints at most 6 for a factory in an hour: past that
  it answers 429 with a message that names the factory, and GitHub is not
  asked. A refused answer never carries a token.
- The wizard asks with the session of the last call the workshop took for
  that factory. Before any person has called since it started, it asks
  nothing and reads as a stranger; the first call starts the checkout's
  refresh at once. A session the workshop no longer takes is dropped.
- The wizard keeps the token in memory only, reuses it until 5 minutes
  before it expires, then asks again. The checkout's git runs with its
  credential helpers turned off (`credential.helper` empty) and gets the
  token only from a `GIT_ASKPASS` script that reads a file of mode 600 made
  for that one run. It is never on a command line, in a URL, in the
  repository's configuration or in a log (AGENTS.md rule 5). If the workshop refuses or cannot be reached, the
  wizard has no token: it reads as a stranger, which fails on a private
  repository with the message it shows for a read that fails. Nothing
  widens.
- What the model reads goes only to the person in the wizard, who is signed
  in. The wizard checks that the person can read the repository on GitHub
  before it opens for them, so it shows nobody what GitHub would not
  *(my call)*.
- Filing is still written with the person's own token. A person who cannot
  open issues on the repository is told so before they start, not at "File
  it".
- The review step says who will see the ticket: "public on GitHub" for a
  public repository, "visible to everyone with access to <repo>" for a
  private one.

## The concierge

The wizard replaces the concierge's request shaping and filing (owner,
2026-11-06). The concierge keeps answering anonymous visitors' questions,
such as why a ticket is not moving.

- The concierge no longer drafts or files. Its `propose_issue` tool and the
  filing gate move to the wizard.
- When a visitor's question turns into a request, the concierge offers
  "Open the ticket wizard". That opens the wizard for the same factory, which
  asks the visitor to sign in first. What was said to the concierge is not
  carried over, because the concierge's chat is anonymous and the wizard's
  belongs to someone *(my call)*. The visitor starts the wizard in their own
  words.
- The deferred concierge branches for web and filing (`concierge-web`,
  `concierge-filing`) are not opened as they are. The plan takes from them
  what the wizard reuses and drops the rest.

## Limits

The wizard has its own limits, set in its settings, in the shape of the
concierge's (`settings::Limits`): messages per person per 10 minutes, drafts
kept per person per factory, tickets filed per person per day, and tokens
per factory per day *(my call)*. The concierge's per-conversation caps (12
messages, 30,000 tokens) are too small for Match, Shape and Review, so the
wizard's are larger, and its tool rounds are counted per turn as the
concierge's are. When a limit is hit, the wizard says which, in plain words,
and stops answering until it resets. The draft is kept.

## Order of work

The hand-off needs the ticket page (#398), which is not built yet. So the
wizard comes after the ticket page in the ticket state epic, and the plan
adds to the ticket page what the dock needs: being shown in the dock with
the header session, Withdraw and "Change it" *(my call)*.

## How it was built (part 8, 2026-11-07)

- **The host.** `industry wizard create` makes the Incus container `wizard`,
  as `concierge create` makes the concierge's: one CPU, 1 GiB, port isolated,
  no nesting, no setuid file left, at a fixed address on the bridge (the one
  below the concierge's), filtered there. It holds git for the checkouts,
  `industry-wizard`, its config, its secrets and its unit. Caddy gives it the
  name `wizard.<suffix>`; no project may take the name `wizard`.
- **Its way to the workshop.** The wizard calls the workshop's `/wizard/*` routes through
  Caddy, as the landing site. The workshop's site refuses the bridge (spec
  `2026-11-01-chat-messages.md`, "The door"), with one exception: the
  wizard's fixed address, on `/wizard/*` only. Every other site answers that
  address with 403, as it does the concierge's.
- **The panel.** On every run, as each factory's user, `tehas panel set
  ticket --label "New ticket" --url <[wizard] url>/f/<factory>` where the
  wizard is on, and `tehas panel clear ticket` where it is off. A factory
  whose tehas has no `panels` is named and skipped.
- **Memory.** The owner chose to start with no `vipune` in the wizard's
  container (the handover's option A). The wizard's memory search is empty,
  and it matches ideas with the code, the docs and the issues. A read-only
  snapshot of the team's store comes later, as its own pull request.
- **Keys.** `INDUSTRY_WIZARD_KEY` is generated by `init` into industry's
  Secrets. `workshop create` gives it to the workshop, `wizard create` to the
  wizard's unit, in a file only root reads, for its environment. The App's
  key stays in the workshop's container: the wizard holds only the short-lived
  read tokens the workshop mints for it (see "Private repositories").

## Left to the builder

- The checkout the wizard reads: where it lives on the host, how often it is
  pulled, how large a file it may read.
- How `vipune` gets onto the host, and whose store the wizard searches. The
  millwright brainstorm spec left it open whether the chat shares the team's
  store. The wizard needs an answer, and the builder brings the options back
  to the owner.
- The tool schemas and the system prompt, built on the concierge's.
- The exact limits' numbers.
- The panel's id. It must not clash with the concierge's `concierge`, and
  tehas allows at most 4 panels.
- The store's tables for drafts and their conversations.

## With Obeya on

This applies to a factory with Obeya on (`[workshop] obeya`), as
tehas-obeya's spec `docs/specs/2026-11-18-obeya.md` describes it. A factory
without Obeya keeps everything above. The wizard's own page is unchanged:
its press still says "File it on GitHub", and it files one ticket.

- **The press.** In Obeya, a person files from a chat with the helper.
  "File it on GitHub" becomes "File the ticket", or "File N tickets" for a
  ticket split into sub-tickets. The words name no tracker. The anti-goal
  keeps its meaning: nothing is written to the tracker before that press,
  and a typed "yes" never files.
- **One filing code.** Obeya files through the workshop's
  `POST /obeya/f/<f>/file`, which hands each ticket to the wizard's own
  filing (`wizard_api::file`): written with the person's own token, once
  per draft as the wizard's filing is, with the wizard's checks of each
  title and text, and with the body's first line "Shaped with the ticket
  wizard.".
- **Sub-tickets.** A filing may hold up to 10 sub-tickets. The ticket is
  filed first and each sub-ticket after it, then each sub-ticket is linked
  to the ticket as a sub-issue, as the person. The ticket is an epic from
  then on. A problem is filed as one ticket, with no sub-tickets.
- **Into an epic.** A filing may name an open epic. Then the ticket joins
  the epic: it is linked as a sub-issue of the epic and put in the epic's
  release, since an epic ships as one. Sub-tickets filed into an epic join
  it with no parent of their own: each is a sub-issue of the epic, and no
  ticket is filed for the parent (tehas-obeya B13, as the prototype's
  `fileDraft` has it). The answer then names the epic.
- **Add to the ticket.** Obeya's press that adds a point agreed in the
  chat to a ticket's text, `POST /obeya/f/<f>/ticket/<n>/text`, writes
  through the same code as a change (`wizard_api::append`), with its
  checks, the person's own token and no comment. It is not a route of the
  wizard's own (`2026-11-05-ticket-state.md`, "With Obeya on").
- **Into the backlog.** A ticket filed into no epic goes to the backlog,
  the last open milestone (`2026-11-12-release-target.md`, "With Obeya
  on").
- **The answer** names the ticket, its sub-tickets, the epic it joined,
  and the release they went to, so Obeya can say where the work went.
- **Chosen.** A ticket a person files into an epic counts as chosen for
  that epic's release, so the refill leaves that release alone (tehas-obeya
  `docs/decisions.md`, "Refilling the next release"). The filing route does
  not record it in `Releases.chosen` yet.

## Related

- `docs/specs/2026-10-30-concierge.md`: the core this builds on. The
  wizard replaces its "shape a request" job and its filing.
- `docs/specs/2026-11-05-ticket-state.md`: sign-in, the ticket page and its
  chat, the "no framing" rule this changes for the wizard's pages, and
  Withdraw, which is added there.
- `docs/specs/2026-11-02-millwright-brainstorm.md`: `vipune` and how it is
  searched.
- tehas `host/docs/api.md`, "tehas panel".
- tehas-obeya `docs/specs/2026-11-18-obeya.md`: Obeya, which files through
  this wizard's code.
