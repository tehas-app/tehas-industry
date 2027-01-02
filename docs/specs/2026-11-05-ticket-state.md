# Ticket state in industry

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

Date: 2026-11-05. Industry keeps each ticket's state in its own database and
manages it from there. GitHub labels become tehas's input and output, not the
place a person reads or manages work. The ticket page of #398 is built on
this.

> **The chat with the assistant is removed in 2.3**
> (tehas-app/tehas-industry#3129). What this page says of the assistant, of a
> person's own chat about a ticket, of its message box and files, and of plugin
> skills in it is not built any more and stays as the record. The presses, the
> history, the progress line and the logbook are, and the logbook has a box of
> its own that posts a comment as the person.

## Why

Managing work through labels takes a lot of clicking, one label at a time,
and the labels together do not say where an issue stands. One issue can carry
`tehas:ready`, `tehas:next`, `tehas:blocked` and `needs-human-attention` at
once. Priority already has one home, foreman's queue order, but the rest of
the state does not. With one state per ticket in one place, the queue can be
managed without guessing what goes where.

## Goals

- One plain state per ticket, which a person can read at a glance: queued
  (with its place), running, planning, held, waiting on a person (and why),
  in review, done.
- A person changes priority and state from foreman's pages, in one action,
  not by toggling labels.
- A history per ticket: each change of state, who or what made it, and when.
- The state database is the base of the ticket page (#398).

## Non-goals

- No change to tehas. It stays as it is, and its labels keep their meaning
  (AGENTS.md rule 1). If industry needs more from tehas, that is a proposal
  in the tehas repository.
- No new GitHub labels.
- Not a replacement for the millwright's tickets index
  (`crates/millwright/src/tickets.rs`), which stays a mirror of GitHub.

## Anti-goals

- A factory that cannot work without industry. With industry gone, every
  ticket must still say on GitHub what a person decided and why, and the
  factory must carry on with labels alone.
- Industry fighting a person. A label a person changes on GitHub is never
  put back.
- Decisions that live only in industry's database.

## Two modes

**Factory alone.** As today. A person labels an issue `tehas:ready`, the
factory builds it, asks with `tehas:question` or parks with
`needs-human-attention`.

**With industry, managed.** `tehas:ready` by hand still starts work. Industry
reads every label into its state database, works out one state per ticket
and keeps it. Foreman's pages show that state and are where a person changes
it. Industry writes the labels that follow from a change, and sends the queue
order to the factory with `tehas order set`.

## Configuration

Managed state is set by industry, with a per-factory override, the same way
tokens and models are:

- `[foreman] tickets = "managed"` or `"labels"` in `industry.toml` is the
  default for every factory foreman runs.
- `[foreman] tickets = ...` in a factory's `factory.toml` overrides it for
  that factory.
- Unset everywhere means `"labels"`: foreman behaves as today. Any other value
  stops `industry` loading the settings (AGENTS.md rule 2).

A factory under `"labels"` gets no state rows, no hold or decision actions
and no state on the ticket page beyond what the labels say.

## Sign-in

A person signs in to foreman with their GitHub account. It uses foreman's
existing GitHub App, which can act for a signed-in person as well as for
itself. The landing site and the chat's site each hold a host-only cookie of
their own: a cookie with a `Domain` is refused by browsers on a one-label
name such as `tehas`, and where it is taken it would reach every factory's
dashboard under the same name. A person signs in once, on the landing site
(owner, 2026-11-05). The chat, without a session, sends the browser to the
landing site's `/auth/pass` with a state and sets a nonce cookie; the landing
site, if the person is signed in there, sends it back to the chat's
`/auth/take` with a one-use code good for a minute, and the chat trades it,
in the browser holding the nonce, for a cookie of its own. Not signed in, the
landing site shows its sign-in page, which comes back to the hand-off. A
sign-out on either site ends both sessions.

- Everything a person does from a page (start, move a `tehas:ready`, hold,
  release, answer) is written to GitHub with their own token, so GitHub shows
  it as theirs and tehas treats it as it would a click on GitHub: its
  allowed-labellers rule and its answer rules apply unchanged. Industry never
  widens who may start work.
- The history and every comment name the signed-in login, not a typed name.
  The unverified viewer name (`crates/foreman/src/presence.rs`) is no longer
  used for anything that writes.
- The landing page, every chat, and a ticket's JSON and stream need a sign-in.
  So do all pages of a factory with a private repository, their JSON and their
  streams. A request without one gets the sign-in page, or 401 for JSON and
  streams. Of a public repository anybody reads the factory's page, its
  milestones, releases and token use, and a ticket's page, which has nothing
  of the ticket in it before a sign-in. This holds whatever a factory's
  `tickets` setting is.
- Who can sign in is GitHub's rule for industry's App: of a private App the
  members of the organization that owns it, of a public one every GitHub
  account. GitHub does not say it for an App that a personal account owns:
  there, count on every GitHub account. Who may change work is still
  tehas's rule (its allowed labellers), applied to the person's own account. The chat's
  acts, which go out as the administrator's word and not under the person's
  token, need an allowed labeller themselves (#1154; the chat spec, "Who may
  act").
- The sign-in page is a standard one: a large tehas logo, the industry's name
  and one "Sign in with GitHub" button, in foreman's theme
  (`crates/foreman/assets/theme.css`), light and dark. The logo is drawn from
  the mark in `crates/foreman/assets/favicon.svg`.
- Callers that are programs keep their own keys, as today: the industry MCP
  server and the model gateway are not behind the sign-in.
- No page of foreman may be framed. The Tokens item in a factory's
  dashboard is dropped (owner, 2026-11-05): over http a session cannot be held
  in a frame on another name, and tehas has no `panel` command. The workshop
  sends `frame-ancestors 'none'` on every page but one exception, which the
  ticket wizard needs (`docs/specs/2026-11-06-ticket-wizard.md`, "Sign-in
  inside a frame"). The ticket page shown in the wizard's dock (`?frame=1`,
  plan part 7, pull request #642) holds its session in the frame and sends it
  as a header, never a cookie. It is shown in a frame nested inside the
  wizard's page, which is itself framed by the dashboard, and a browser checks
  every ancestor. So it sends `frame-ancestors` naming exactly two origins:
  the factory's dashboard origin and the wizard's origin, `[wizard] url`.
  Nothing else may frame it, and without `?frame=1` it is not framed at all.
- A sign-in is tied to the browser that started it by a nonce cookie, so no
  one can hand a person a callback that signs them in as someone else.
- The App's client secret is in industry's Secrets. A person's token is held
  only in foreman's memory for the session and never written to the store,
  a log or the repository (AGENTS.md rule 5). A restart signs everyone out.
- What the queue sends on its own (the start order, through industry's gate)
  is sent as industry.

## What lives where

| | GitHub | Industry's database |
|---|---|---|
| Labels, as tehas reads and writes them | yes | read in |
| What a person decided and why | a comment on the ticket | linked to the comment |
| Holds | a comment, and no `tehas:ready` | the hold and its reason |
| The ticket state | follows from the labels | one row per ticket |
| Queue order and pins | no; the factory holds the start order (`tehas order`) | yes, as today |
| History of states | no | yes |
| The ticket chat (#398), one per person | what someone pressed "Add to logbook" on, decisions and actions, as comments | each person's conversation, seen only by them |
| Tokens per ticket | no | read from the gateway, as today |

Anything in industry's database that is lost costs convenience, not
knowledge: the state is rebuilt from labels and comments on the next sync,
and the order is industry's own today too.

## How state changes

Every change goes through one pure function (AGENTS.md rule 4): given the
stored state, the labels as read and the action, it returns the new state and
the label changes and comment to write. The caller reads GitHub and the
factory and applies the result. It is beside `queue::pick` and `queue::apply`
in `crates/queue`.

The inputs are:

1. **A label read on sync.** A label the factory writes (`tehas:running`,
   `tehas:planning`, `tehas:refreshing`, `tehas:awaiting-merge`,
   `tehas:shipped`, `tehas:question`, `needs-human-attention`) moves the state
   and is never written back by industry. A label a person writes
   (`tehas:ready`, `tehas:blocked`, `tehas:plan`,
   `tehas:refine`, `tehas:lean`) is an action by that person: industry takes
   it, records who and when, and does not undo it. A plugin's phase of the
   ticket flow (tehas 2.1) is a label `tehas:p-<plugin>-<phase>` that
   industry does not know. It moves the state to a phase named by that
   label, which the queue, the ticket page and Obeya (kind `phase`) show
   as it is: never dropped, hidden or refused. A label of tehas's own
   flow says more and wins (a run, a planning turn, a refresh, shipped, a
   person needed, a question, a pull request that waits for a merge), and
   on the ticket page a hold does too. A phase wins over what only the
   queue sees, its cross-project hold and an open pull request that closes
   the issue, so the two pages agree (`queue::ticket::phase_of`). Any other
   `tehas:` label industry does not know is shown among the ticket's
   labels by its name.
2. **An action on foreman's pages** by a signed-in person: move, pin, hold,
   release, start, answer a decision, reply to the planner, close. Each
   writes the labels it needs and, for a hold, a release, a reply or a
   close, a comment on the ticket, as that person. An answer ticks its box
   in the question comment instead.
   A close also closes the issue (see "Close a ticket, as the person" below).

Who set a label comes from the issue's timeline label events, read in the
sync. A label written as foreman's App is the queue's.

`github::state` (`crates/foreman/src/github.rs`) already works out where one
issue stands for the queue from its labels. The new function starts from it
and adds what labels cannot carry: held, and the reason a ticket waits.

### Holds

A hold ("don't touch this until I say so") is:

1. a comment on the ticket naming who held it, why, and that adding
   `tehas:ready` again releases it;
2. `tehas:ready` removed, so a factory working alone does not start it either;
3. a row in industry's database, so the queue view says "held" with the
   reason, and the queue never puts it in the start order.

Releasing is adding `tehas:ready` again, from the page or on GitHub.

- Only a ticket that has not started can be held: not one running, planning
  or in review. A cycle is never stopped (AGENTS.md rule 3).
- A held ticket waiting on others loses `tehas:blocked` too, since tehas
  starts a lone blocked issue once its blockers close. The hold comment lists
  what it waited on, and a release puts it back.
- The hold comment carries a hidden marker. A hold is live until `tehas:ready`
  is added after it, so it is rebuilt from GitHub when the store is lost.
- A comment that begins with the marker holds even when the rest does not
  read as the workshop writes it (#1269). Its author is the holder, and its
  reason says what did not read. A person's hold is never ignored.
- The millwright respects a hold by reading that marker on GitHub, not
  industry's database, so it holds without industry too. Its skill and
  scripts change for this.

### Decisions

The checkboxes tehas writes in a question comment are shown as buttons in the
ticket page's chat. Any signed-in person can press one, and it is always
taken as the person pressing it:

- The button updates the GitHub ticket through the API with that person's
  token: it ticks the box in the question comment, or posts the reply, as a
  tick or a reply on GitHub would. The record is on GitHub, with their name.
- The chat and the history show who pressed it and when.
- Whether the answer counts is still tehas's rule: it counts answers only from
  an account that may authorise work. When it would not count one, the page
  says so in plain words before the press, and does not write it.

A button answers a `tehas:question` or a plan question, and offers a retry
(`tehas:ready` again) on a parked ticket. Anything else is a written reply,
posted as a comment.

#### Answering a planning question (tehas-obeya#33)

tehas tells a tick from a reply, and acts on each differently
(`console/dispatch/src/questions.rs` and `decide/plan.rs` in tehas):

- **A tick** is read from the factory's newest question comment of the
  ticket, the one with `<!-- tehas:question kind=plan issue=<n> turn=<t> -->`
  written by its own login. It counts when the comment's last editor is an
  account that may authorise work and exactly one box is ticked. A tick on
  the last box, always "End this planning session", ends the session with
  no turn. A tick on "Update this issue" makes the drafted plan the issue's
  text. tehas takes `tehas:question` off itself.
- **A comment** after the question, by an account that may authorise work,
  is a reply. tehas passes it to the planner, and a new turn runs.

The view's `question.choices` are the unticked boxes of that same
question, each label exactly as tehas reads it (`queue::question::boxes`),
so every choice offered is one the tick takes, and none once a tick that
counts is on it. The millwright's ask is read apart, with its own
answers.

So the answer press, `answer {"choice"}`, ticks and never comments. The
workshop finds the factory's newest plan question of the ticket among its
comments (a marker in anyone else's comment is no question) and, as the
person with their own token, saves the comment with the box whose label is
exactly the choice ticked and every other box empty
(`queue::question::tick`, pure). It reads the comment afresh first and saves
only when it still reads as the body the tick was made from. It posts no
comment and changes no label. The chat keeps "<login> answered: <choice>"
as the record. It refuses with 409 and:

- "That is not one of the question's choices." when no box has that label;
- "The question is answered already." when there is no plan question, or a
  box is ticked and the comment was last saved by an account whose tick
  tehas takes (a person it takes work from, or the factory's or the
  millwright's own login). A box ticked by anyone else does not count, and
  is taken off with the person's tick;
- "The question changed while it was being answered. Look at it again."
  when the comment changed between the read and the save.

The person must be an account the factory takes work from, as for the other
presses. A press with no token of the person's own is refused: "Your own
sign-in is needed to answer as yourself. Sign in again." There is no other
account to fall back on: tehas refuses an end of the session saved by the
fixer.

The reply press, `reply {"text"}` (1 to 4000 characters), posts the
person's words as a comment, which tehas reads as their reply to the
planner. It is offered only while a question waits (the state that offers
the answers): elsewhere it is refused with "No question of the planner waits
for a reply." The view's `actions` then holds `{"kind": "reply", "text":
"Reply to the planner", "enabled", "why"}`, and the answer to the press has
`said`: "Your reply is sent to the planner. It reads it on its next turn."
The assistant never proposes a reply: the words are the person's.

#### Pending presses

The factory acts on a press at its next look, a minute or two later. Until
then the ticket's labels still say what they said, so the press would be
offered again. Every press the factory acts on later (start, retry, plan,
refine, hold, release, answer and reply) is kept as pending on the ticket in
the workshop's store: its kind, its choice for an answer, who and when. A
new press replaces it. The ticket's view has
`"pending": {"kind", "choice", "by", "at", "stale"}` or null.

- The same press again (the same kind and choice) is refused with 409:
  "That is sent already. The factory acts on it at its next look." A second
  reply counts as the same press: tehas reads only the newest reply, so it
  would hide the first.
- It clears when the sync records a change of the ticket's labels or state
  at or after the press that someone other than the presser made, such as
  the factory taking `tehas:question` off, or when the ticket closes. The
  press's own label change does not clear it.
- After 30 minutes it is `"stale": true`: it no longer refuses a repeat,
  and Obeya says that the factory has not acted on it yet.

### Ranking by hand

A person ranks from the workshop's queue or the ticket page, which feed the
same ranking. Since tehas v0.29.0 there is no `tehas:next` label: the factory
does not read one, and industry neither writes nor reads it (#1029).

## The ticket page

Its home is the factory's host site, `<factory>-host.<suffix>/ticket/<n>`
(spec `2026-11-08-host-bridge.md`, "The host site"). Under the host
bridge, the factory's dashboard links a ticket at
`<factory>.<suffix>/host/ticket/<n>`, which sends it on to the ticket's
page in the shell; industry's own pages link that page directly (#2098,
spec `2026-12-01-ui-layer.md`). The chat site keeps it at
`/<factory>/ticket/<n>` for the wizard's frame.

Mocked up in `docs/specs/2026-11-05-ticket-state/ticket-page.html`, in
beesknees26 (`crates/foreman/assets/theme.css`). It works on a phone and a
wide screen: side by side on a wide one, a Chat and Logbook switch on a phone.

- **The chat is the one place to act.** It reads like a messaging app:
  bubbles, yours on the right, state changes as small lines between them,
  questions with their choices as buttons, quick actions (start, hold, to the
  top, retry, plan) above the message box.
- **The chat is about this ticket only.** It may link to other tickets, and
  the assistant in it may read other tickets and their comments to answer,
  shown as a read-only reference. It never acts on another ticket and never
  moves the conversation to one: every button and quick action is about the
  ticket the page is for.
- **The chat is per person.** Each signed-in person has their own chat with
  the assistant about the ticket, which no one else sees. What comes out of
  it goes to the logbook, where everyone sees it.
- **Everyone sees the latest decisions.** A decision anyone posts to the
  logbook also shows in every person's chat as a line between the bubbles
  ("teammate held #398 · in the logbook"), so no one decides on an old
  picture. The assistant reads the logbook before it answers.
- **The chat is locked while the ticket is worked on.** While a cycle runs
  on it, a planning turn runs, or a cycle refreshes its pull request
  (`tehas:running`, `tehas:planning`, `tehas:refreshing`), nothing can be
  posted to the logbook from the chat: no "Add to logbook", no decision
  buttons, no quick actions. The person can still talk with the assistant. A
  line at the top says what runs and that logging opens again when it stops.
  Between planning turns, when a question waits for an answer, the chat is
  open, so the question can be answered. The lock is checked again on the
  server when a press arrives, not only in the page.
- **While locked, a person can ask how the work is going.** The assistant
  answers from what industry already reads, without touching the run: the
  step the cycle or planning turn is on, how long it has run against the
  usual for this factory, the tokens it has used, when it last did something,
  and whether anything looks stuck. It says plainly when it cannot tell. It
  never stops, retries or changes the run from the chat (AGENTS.md rule 3).
- **A part of an epic waits only on what it needs** (amended 2026-11-19,
  #1407). An epic's order ranks its parts and never holds one: parts start
  in parallel unless their paths overlap. A part that needs an earlier
  part's merged code says so with a blocked marker and a reason, like any
  other ticket. While a ticket its marker names, or one it is linked as
  blocked by, is still open (`State::Waits`, as the queue reads it), nothing
  on the page sends this ticket to the factory: "Start", "Retry", "Plan" and
  "Refine" are greyed out. A line at the top of the chat says so, as the
  working lock does: "Part 3 of epic #405. It waits on #423 and #424, and
  can be assigned to be worked on once they close." The tickets named are
  links. The logbook stays open: talking, holding, moving it in the
  order and adding to the logbook all work. When the last one closes, the
  line goes and the buttons open. The server checks this again when a press
  arrives.
- **No label names on the page.** The chat and the logbook say what a label
  change means, in plain words, never the label: "jules assigned this to be
  worked on" for `tehas:ready`, "jules asked for a blueprint" for `tehas:plan`,
  "jules held this" for a hold, "the factory started work" for
  `tehas:running`, "waiting on an answer" for `tehas:question`. The words for
  each label live in one table in the code, so the page and the assistant say
  the same thing. A hold comment on GitHub still names `tehas:ready`, since
  someone reading GitHub without industry needs it to release the hold.
- **The logbook is the reference.** A plain read-only list of the ticket's
  comments on GitHub, with who and when, set apart from the chat. It has no
  message box and no buttons. A long entry is cut, and says how many
  characters are left out and links the rest on GitHub. The assistant is
  told the same, with the entry's id, and reads an entry whole by that id
  (`read_entry`), so it never takes a cut text for a whole one.
- **The chat posts to the logbook only on a press.** A message stays in the
  chat until someone presses "Add to logbook" on it; a decision button or a
  quick action is that press. Each press posts one comment to the ticket on
  GitHub as the person who pressed it, and the bubble then says so.
- **The box takes files (#970).** While a message goes the box is locked
  and keeps its text; it grows with the text up to ten lines. Where the
  assistant answers, a message can carry up to five files: text, Markdown,
  CSV, PDF, Word, Excel, PowerPoint, OpenDocument, RTF and PNG, JPEG, GIF or
  WebP images, 10 MB each and 20 MB together. The workshop reads each to
  text before it keeps any: documents in Rust, images with the
  `[workshop] vision_model` when one is set and with OCR (tesseract) when it
  is not or does not answer. A file that cannot be read refuses the whole
  message, with the reason. The text is kept in the person's own chat for
  the assistant; the chat shows the file as a chip with its name, kind and
  size, and nothing of a file goes to the logbook.
- **Withdraw.** A ticket filed with the ticket wizard can be withdrawn from
  its page until production starts: while it is new, held, queued, or being
  planned between turns. Withdraw closes the issue as not planned, with a
  comment saying who withdrew it and the reason they gave, written with the
  person's own token, and the logbook shows it. It is not offered while a
  cycle, a planning turn or a refresh runs, or once a cycle has started or a
  pull request exists (AGENTS.md rule 3). The person can then hold the ticket
  or ask in the chat instead. It is shown to the person who filed the ticket
  and to anyone GitHub lets close it: the workshop asks GitHub before it shows the
  button, so it never shows one that will fail.
- **"Change it".** The same people can change the filed issue's title or
  text from the chat. The chat proposes the new text, the person sees it, and
  only their press on "Save to GitHub" writes it, with their own token. The
  logbook shows the change. The chat's lock applies: not while a cycle, a
  planning turn or a refresh runs. The server checks both again when the
  press arrives (spec `2026-11-06-ticket-wizard.md`, "Walking back").
- **Plugin skills.** The skills a factory's people granted to the
  assistant follow its rules in its system message, one section per plugin,
  before the ticket, within 8192 bytes; its rules come first. A change it
  proposes in such a turn says "Shaped with <label>" in the card's head,
  above the whole new title and text, and its answer in that turn shows
  links and addresses as text, not as links. Shaping is sticky in a
  person's chat: once a turn was shaped, a later turn whose skills cannot be
  read is shaped too, with the labels of the chat's earlier changes, or "a
  plugin" when none is known.

### The progress line

At the top of the ticket page, above the chat and the logbook, a horizontal
line shows where the ticket is in the factory, and while the factory works on
it, how far that work has got (owner, 2026-11-05). Mocked up in
`docs/specs/2026-11-05-ticket-state/ticket-progress.html`, every state
behind a switch.

**The stages**, left to right: Prototype, In line, Planning, Production,
Review, Shipped. They are the factory dashboard's stages, with its Building
named Production.

> Changed in industry 2.0: tehas 2.0 has no Protolab (tehas#2826, T14),
> and it is parked (`docs/specs/parked-protolab.md`). The first stage stays
> and is renamed Idea (the owner, 2026-11-22): current while the ticket is
> not yet in line, with the box on it, and done once it has gone in line,
> closed or not. It has no dashed "none" and no box of a prototype. What follows about the
> prototype is the record of 1.x.

- Each stage is a dot on the line with its name and one short fact under it:
  done (✓), current, or not reached.
- Prototype is drawn dashed with "none" when the ticket has no prototype.
  Planning is drawn done with "skipped" when the ticket went to the line
  without one.
- **Stopped is not a stage.** When a run stops, the stage it stopped in turns
  red and is named "Production · stopped" (or "Planning · stopped"), with
  where and when under it. That stage never gets a ✓. The stages after it
  stay greyed, so the ticket plainly still has a way to go.
- Review is the stage while the pull request waits for a person to merge.
  Merging is not a step of Production: when the factory hands over,
  Production is done and Review is current, drawn paused in the review
  colour.

**The detail box** sits under the current stage, in that stage's colour,
with a pointer to its dot, so it reads as part of that stage. Shipped, the
last stage, has one too.

- It has one height in every state, so the page does not move when the state
  changes, and its content is centred in it vertically.
- It is at least two stages wide and widens when its content needs it, so
  each row stays on one line. It moves sideways to stay inside the card, and
  its pointer stays on the dot. On a phone it is the card's width and its
  rows may wrap.

**What the box says**, by state:

| State | The box |
| --- | --- |
| Prototype | "A prototype is up", a link to it, and when it was built |
| In line | Its place in foreman's order ("3rd in line") and the tickets ahead, as links |
| Planning, a turn runs | The turn ("turn 2") and how long this turn has run |
| Planning, the turns not read | "The factory's planning turns could not be read." and "not read" under the stage, when the status read but its `planning` did not read whole |
| Planning, a question waits | "Waiting on an answer. The plan has one open question. Answer it." |
| Production | The step in plain words ("Reviewing through lenses"); the round as "round 2 of 3" with one segment per round; how long this step has run; a row of one tick per step, the current one strong ("step 9 of 11") |
| Production, the run not read | "The factory could not read all of its running cycles." and "not read" under the stage, when the status read but its `running` did not hold every cycle, and this one is not in it |
| Review, the update not read | "The factory could not read all of its running cycles." after "The factory is updating the pull request", on the same condition |
| Review | "Waiting for a person to merge" and the pull request, as a link. No tick row |
| Stopped | Why, in plain words ("Stopped while fixing review findings"), the round it stopped in, and "Waits on a person: retry or change it". No tick row |
| Shipped | "Shipped", the pull request and who merged it, the milestone; then planning time, production time and tokens |

- **Time is shown only for work the factory does**: a planning turn and a
  production step. Nothing says how long a ticket has waited for a person or
  in the queue, not in the box, not under a done stage and not as a total
  (owner, 2026-11-05): a done In line has no fact under it, a done Review
  says "merged". No time is compared with a usual one: run times vary too
  much to say how far a run has got. Steps and rounds say that.
- A planning turn has no round limit in tehas, so a turn is "turn 2", never
  "2 of N".
- Step names and stop reasons are plain words from one table in the code,
  like the label words above, never tehas's step names (`lens-review`,
  `commit-pr`).
- What the box cannot know is left out, not guessed: a factory that does not
  report rounds gets no round segments, one that does not report a step
  count gets no tick row (AGENTS.md rule 2).

**States outside the table** (builder's call, 2026-11-05, for the owner to
check):

- Held: In line is current, and the box says "Held by jules" and the reason.
- Waiting on other tickets (`State::Waits`): In
  line is current, and the box names what it waits on, as links, as the
  chat's waits line does.
- A question during a production cycle: Production is current, drawn paused
  in the review colour, and the box says "Waiting on an answer", as in
  planning.
- The factory updating its pull request (`tehas:refreshing`): Review is
  current, and the box says "The factory is updating the pull request", with
  its time, since that is factory work.
- Retried after a stop: the stage it stopped in loses its red, and the line
  shows the new run. The stop stays in the history and the logbook.
- Closed without merging: the line ends at the stage it reached, greyed, and
  the box says "Closed without shipping" and who closed it.
- A factory under `tickets = "labels"` shows the line too, its stage read
  from the labels as `github::state` reads them today, without held.

**Where it comes from.** The stage comes from the ticket's state (above). In
line comes from foreman's queue order, tokens from the gateway as today, the
pull request, who merged it and the milestone from GitHub. Planning and
production times are the sums of the ticket's planning turns and cycles in
`tehas history --issue N` (`started` to `ended`), so a ticket older than
industry's store has them too. The prototype's address is the one the front
already serves (`lab-<issue>`, `crates/front/src/route.rs`). The run's
progress comes from the factory, through its API only (AGENTS.md rule 1):

- Today `tehas status --json` gives each running cycle its `issue`, `since`
  and `step` name, and each planning turn its `issue`, `turn` and `since`.
  That is not enough for the box: no step number, step count, round or round
  limit, and no time the step started.
- pi-rukas already reports all of these in its `step-started` events
  (`stepNumber`, `stepTotal`, `round`). A proposal in the tehas repository
  asks for them in `running[]` of `tehas status --json`, with the round limit
  of the step and when the step started, and for the round and step number
  in a parked line of `tehas history`, so a stopped ticket can say where it
  stopped. Whether a ticket has a prototype, and when it was built, is asked
  for in the same proposal. Industry files it in the tehas repository and
  proposes the shapes, after pi-rukas's names: `stepNumber`, `stepTotal`,
  `round`, `roundLimit` and `stepSince` on a running cycle. `factory-api`
  reads `planning[]` too, which it does not today.
- The progress line waits for that release (owner, 2026-11-05): it is built
  against the new fields, and a factory on an older tehas shows the stages
  with the step name only. The `factory-api` crate gains the fields, which
  changes its public items: the pull request says so, and the end-to-end repository is
  updated in a pull request of its own.
- That release is tehas v0.25.0 (tehas#1579). The workshop reads the two
  through industry's gate, which allows `factory status <p>` (the factory's
  `tehas status --json`) and `factory history <p> --issue <n>` (its `tehas
  history --json --issue <n>`) for the factories of `[workshop]`, and keeps
  each answer a few seconds so a page does not ask on every redraw.

## GitHub's own fields

Labels stay tehas's input. Beside them, a managed factory's tickets use
GitHub's own structures where GitHub has one, so the ticket reads right on
GitHub too:

- **No assignee** (owner, 2026-11-05). GitHub takes no App's bot account as
  an assignee: its assignable check answers 404 for a factory's App login and
  204 for a person. The ticket page and the logbook say who started work and
  that the factory works on it; nobody is assigned.
- **Type: Feature, Bug or Task**, GitHub's standard issue types, from the
  title's conventional-commit prefix: `feat` is Feature, `fix` is Bug, the
  rest (`chore`, `docs`, `test`, `refactor`) Task. An epic is Epic when the
  organisation defines that type, otherwise Feature. A type a person set by
  hand is kept.
- **No Priority field** (#822). The order reaches the factory by one
  signal, `tehas order set` (spec `2026-10-29-millwright-chat.md`, "How the
  factory follows it"). A Priority written from the queue was a second
  signal the factory could order by, so industry writes none and reads
  none. A Priority a person sets on GitHub is theirs and is left alone.
- **Relationships: sub-issues and "blocked by".** An epic's parts are its
  sub-issues, as the queue already reads them (`github::parts`). Only a real
  dependency becomes a "blocked by" link (amended 2026-11-19, #1407): the
  blocked marker tehas counts does, so a ticket shows on GitHub what it
  waits on. The marker stays too, since tehas counts it. The epic's order
  does not: it lives in the ranking, which only orders. A "blocked by" link
  the App wrote means "this issue needs that issue's merged code", and
  nothing else.
- **Development: the cycle's pull request** is linked to its issue, as the
  closing reference already does. Industry only checks that it is there.
- **Milestone: see Milestones below.** Projects stay the owner's.

Industry writes these as the App. A field a person changes on GitHub is read
back like a label: their change stands. None of them carries order to the
factory: that is the start order alone.

### What holds a ticket on its blockers

The factory holds an issue, and stays the authority on it, while either is
true (its dispatcher's `blocked_ok` and `links_ok`, in tehas v0.25.1 and
later):

- it carries `tehas:blocked` and the counted marker names an open issue, or
  that marker is missing or does not read;
- a "blocked by" link points at an open issue, in any repository, whatever
  its labels. A link a person set by hand holds the same as one the App
  wrote.

Who wrote a link decides what industry may do with it (amended 2026-11-19,
#1407):

- A link the App wrote that no blocked marker on the issue names any more
  is retracted on the next fields pass: the marker was its only reason. A
  marker in any comment, by any account, or in the body keeps it, and so
  does a marker that does not read, since nobody can tell what it names.
  When GitHub refuses that, the link stays, and the log says so once: a
  person removes it. It is tried again once either issue changes, or after
  a day.
  An issue with more comments than the read sees keeps all its links: an
  older comment may name the blocker.
- A person's link stands. So does a link whose author the read cannot see
  (the newest event that added it is past the events read), since it may be
  a person's (AGENTS.md rule 2). The App is a bot with the App's login: a
  person whose login is the App's name is still a person. Industry never
  removes a link it did not write.
- Industry writes no link that would close a cycle of links. It says the
  cycle once, naming each issue on it, and a person cuts one of its links.
- From 2.0 the retraction cannot be held off: 1.x's `[workshop]
  retract_links = false` is gone (#1622). A person who wants to keep a link
  the App wrote adds it again; then it is the person's, and it stands.

Industry reads both forms in one module, `queue::blocked`, only so it never
ranks, orders or offers Start for an issue the factory would hold. A link to
an open issue of the same repository is a wait on that issue. A link to
another repository, or a list of links that cannot be read whole (more than
the 50 read, or a node without its state), holds the ticket with no blocker
named, never lets it through (AGENTS.md rule 2). So does a `tehas:blocked`
whose counted marker is missing or does not read. On the ticket page and in
its history such a ticket reads "Blocked on a ticket not named here", and
"Start", "Retry", "Plan" and "Refine" are greyed out as they are for a wait.
The millwright's epic chain reads the links the same way. Nothing is asked of
the factory: a factory run on its own keeps both holds (owner, 2026-11-12,
#1001).

## Milestones

A managed factory's releases are GitHub milestones, kept by industry by
default. Amended on 2026-11-19 for industry 1.0: a factory may also keep
them by hand or have none (`2026-11-12-release-target.md`, "Who keeps the
milestones"), and industry keeps three, current, next and the backlog
(same spec, "Three milestones").

- **A milestone is a named minor release:** a version made by industry and
  a name of an adjective and an animal, as "0.9 Ripeä Ilves". The version
  follows from the project's latest release tag (semver), and industry only
  ever makes minors.
- **No majors** (owner, 2026-11-19). Industry never makes, proposes or
  renames to a major. A person decides and designs one, since outside users
  may depend on a single release; a milestone titled as a major past the
  latest release is not industry's, and it is left alone. Names
  come from two fixed lists, not from a model: 200 adjectives
  (`docs/specs/2026-11-05-ticket-state/adjectives.txt`) and 200 animals
  (`animals.txt` beside it), which the builder moves into the code. Neither
  word repeats within a project's last 50 milestones; patches do not count,
  as they have no name of their own. The pick is a pure function of the
  project's milestone history and the new version (AGENTS.md rule 4), so the
  same history gives the same name. The name is set when the milestone is
  made. The name is in Finnish, adjective and animal
  both, and the animals are Finnish fauna only, wild species native to
  Finland: karhu, ilves, ahma, hirvi, poro, norppa, metso, joutsen, kurki,
  korppi, hauki, saukko, jänis and the like. Both words are in the basic form
  (nominative singular). The name keeps its letters (ä, ö) in the milestone's title; the
  tag is the version only.
- **There are always a current milestone, a next one and a backlog.** The
  current one is the latest released minor (say 0.9 Ripeä Ilves, out as
  0.9.0), which takes the patches. The next one (0.10) gathers the epics
  pulled into it. The backlog (0.11) is the last open one, where work no
  person placed waits. When the next one is released, the current one
  closes, the next becomes current, the backlog moves one minor up under
  its own name, and a new next is made at its old version with a fresh
  name. The same with Obeya on or off (`2026-11-12-release-target.md`).
- **Epics are pulled into a milestone by a person,** in a new Milestones view
  of the factory: the current and the next milestone side by side, the open
  epics not in either, and each milestone's progress. Pulling an epic in sets
  it and its parts to that milestone on GitHub, as the person who pulled it.
  The view is served by industry and plugged into the factory's dashboard as
  the concierge is.
- **Bugs and chores add up on their own.** A Bug or Task closed as completed
  that no milestone holds is put in the current milestone, toward its next
  patch. A patch has no name of its own: 0.9.1 is still Ripeä Ilves.
- **A release is formed by a press, never on its own** (AGENTS.md rule 6).
  Amended on 2026-11-21 (#1502): with `[release] roll = "prepare"` industry
  opens the version bump of a finished release on its own, and a person
  still merges it (`2026-11-12-release-target.md`, "The release rolls on
  its own").
  "Release a patch" in the Milestones view shows what the patch holds, then
  opens a version-bump pull request for the next patch version, as the person
  who pressed it. "Release the minor" does the same for the next
  milestone's own version once its epics are closed.
  - A person merges the pull request; nothing merges on its own.
  - Once it is merged, industry tags the merge commit with the version, as
    the App, and records who pressed and who merged. For a minor it then
    closes the current milestone, makes the released one current, and rolls
    the backlog as above.
  - Which files carry the version, and how they change, is a per-factory
    release setting. A factory without one shows no release buttons
    (AGENTS.md rule 2). What the project's CI does with the tag stays the
    project's.

### A few writes a pass

Settled on 2026-11-19. Every factory of an industry writes as one GitHub
App, under one rate limit. A project made managed has every open ticket in
no release and without its type, so one pass would write hundreds.
Instead, each milestones pass (one in five minutes) places at most
`queue::budget::WRITES_PER_PASS` (20) strays, and the issue types and
"blocked by" links take at most 20 requests in each window of two minutes
(`queue::budget::first` and `may_write`, pure functions with their own
tests). A sync runs at once on a person's move, and on the factory's
events and its own two-minute timer no sooner than two minutes after the
last sync began (`queue::budget::sync_wait`), so the fields write only on a
sync after their window is over; the sync itself still reads and records
the tickets each time. The next
pass reads the tracker again and writes more. A pass that placed strays
waits for a sync that began after the pass began. A sync that began while
the pass was still writing may not have read every write, so up to 20 of
the same placements can be written again; they change nothing. A write the
rate limit refuses ends
the pass; the client holds every request to that budget until GitHub's
reset, the log says so once, and the next pass after the reset goes on.
The epic label stops at the first refusal for the same reason.

### GitHub's budget

Settled on 2026-11-19. The factories, the workshop and industry's loop
spend one GraphQL budget an hour on the App's installation. Each sync reads
every open issue, so it is most of what the workshop spends. Three rules
keep it in bounds:

- **A floor between syncs.** The factory's events, read every 30 seconds,
  and the sync's timer share a floor of two minutes between syncs of one
  factory (`queue::budget::SYNC_FLOOR_SECS`). A person's press still syncs
  at once.
- **The closing pull requests' labels apart.** The issues read no longer
  asks for the labels of the five pull requests that may close each issue,
  which were half of what a page of it cost. One read of the open pull
  requests' labels (100 a page, a point each) puts them back, and one by id
  covers a pull request that read missed (100 ids a request), so a stuck
  pull request reads as it did. When those reads cannot give every label
  (more than ten pages of open pull requests, a failed request, an id
  GitHub does not resolve), that sync reads the issues again with the
  labels nested, as before, and the log says so.
- **Smaller pages of pull requests awaiting review.** Industry's loop reads
  them 25 a page, oldest first, up to 100. Pages that do not add up to
  GitHub's count give no count, as a list past 100 does.
- **Reads kept a short time.** The workshop keeps what it read, so its
  readers do not ask the same question twice within a short time. Each
  reader names how old a kept read it takes, and a read is never served
  past that age, nor after the workshop wrote anything to that repository
  since the read began: a person never sees their own change missing. The
  sync always reads fresh. The milestones pass takes the open epics from
  the sync's read when it is under three minutes old. The fields pass keeps
  the organisation's issue types for ten minutes, and takes its own last
  read of the issues' fields (at most ten minutes old) only while the sync's
  read, made after it, shows every open issue with the same title, update
  time, type and "blocked by" links. A REST list (tags, milestones, a
  milestone's issues) is asked again with the ETag of its last answer, and a
  304 costs nothing; a list whose `since` moves on each pass is not. A write
  moves the repository on both when it goes out and when its answer is
  back, so a read made while it was out is not served after it either.

Each program logs what it spent once an hour, by request, with the reads
it served from what it kept as hits, and once more
when less than a tenth of a window is left (`deploy/README.md`, "What the
app spends").

### Prereleases and a project with no release yet

Settled on 2026-11-19. The version a milestone takes follows from the
project's highest release tag (`queue::milestone::standing`, a pure
function with its own tests).

- **A prerelease counts.** A tag `vX.Y.Z-alpha.N`, `-beta.N` or `-rc.N`
  says X.Y is under way. A project at `v1.0.0-beta.9`, above `v0.32.0`, has
  1.0 as its current milestone, which takes the fixes, and 1.1 as the next.
  Milestones left behind at a lower minor close. A final `vX.Y.Z` comes
  after its own prereleases; any other shape (`-dev.1`, `-beta`, `+build`)
  is not a release.
- **A project that tags prereleases makes its own releases.** While its
  highest tag is a prerelease, the Milestones view offers no release press
  (no patch and no minor) and says the project makes its own
  releases; a press sent anyway is refused. Industry tags as the App, and
  such a project releases through its own workflow, which may refuse a tag
  a bot pushes (tehas's `release.yml` does): an App tag would take the
  version and nothing would build. The milestones still follow its tags.
  Once its highest tag is a final release, such as its own 1.0.0, which
  moves no milestone, the presses are offered again. Industry never tags or
  bumps to a prerelease.
- **A project with no release tag starts at 0.1.** There is no current
  milestone yet, as nothing is out to patch: 0.1 is the next one and 0.2
  the backlog. No patch can be pressed, nothing closes, and no closed bug
  joins a milestone until there is a release. The first "Release the
  minor" makes v0.1.0; once it is tagged, 0.1 is current, the backlog
  moves up to 0.3 under its name, and a fresh 0.2 is next.

## With Obeya on

This applies to a factory with Obeya on (`[workshop] obeya`), as
tehas-obeya's spec `docs/specs/2026-11-18-obeya.md` describes it. A factory
without Obeya keeps everything above.

- **The words for the milestones.** Since industry 1.0 (owner,
  2026-11-19, option A, which replaces tehas-obeya's A8), Obeya and
  industry use the same three words: current (the latest released minor,
  which takes the patches), next (the minor worked toward) and the
  backlog. "Live" is no release's name. The milestones pass keeps them,
  rolls them when a minor is released, and puts every open ticket in one,
  as for any factory whose milestones industry keeps
  (`2026-11-12-release-target.md`, "Three milestones").
- **Approve is start** (A12). Obeya's "Approve" on a ticket that waits for
  the person's go-ahead is the ticket page's start, the same press.
- **Work in progress stays whole** (A13). An epic with a part being planned
  or built is frozen: its tickets keep their text, and Auto release leaves
  it where it is. Since 2026-11-21 a freeze does not affect prioritization:
  a person may move or pin frozen work, from any page or through the
  millwright. `queue::apply` moves or pins a running or planned ticket, and
  an epic whose part runs, is planned or has its pull request refreshed,
  and `queue::release::place` moves it to another release. The work goes
  on wherever it sits. Holds, presses that start work and answers follow
  the ticket page's own rules.
- **The ticket page's presses, as the person.** Obeya makes the ticket
  page's presses through the workshop's
  `POST /obeya/f/<f>/ticket/<n>/act`, which runs the same press code as the
  ticket page, as the signed-in person, so the ticket page and the
  millwright see an ordinary press by that person. A comment goes through
  `POST /obeya/f/<f>/ticket/<n>/comment`, which warns before a comment that
  the millwright would take as the answer to its ask. The kinds of a
  press are `start`, `hold {"reason"}`, `release`, `top`, `retry`, `plan`,
  `refine`, `answer {"choice"}`, `reply {"text"}` and, since 2026-11-21,
  `close`. An answer ticks its box in the factory's question and a reply
  posts the person's words (see "Answering a planning question"). The
  answer is the ticket's view, with `pending` (see "Pending presses"), or
  409 with `{"error"}` and the sentence of the rule that refused it.
- **Close a ticket, as the person** (owner, 2026-11-21). Obeya closes a
  ticket through the same route:
  `{"kind": "close", "reason": "completed" | "not_planned" | "duplicate",
  "of": <m>, "note": "<text>"}`. `of` is for a duplicate alone, and
  names another issue of the same repository; `note` is optional, at most
  2000 characters. The rule is `queue::ticket::close`, a pure function:
  - refused while the ticket is being planned or built, or a cycle works
    on its pull request (the same `underway` rule as A13): "#n is being
    worked on. It can be closed once that ends." Work in progress is never
    pulled;
  - refused for an epic with open parts: "Epic #n has 3 open tickets.
    Close them first." ("1 open ticket" for one);
  - refused for a closed ticket: "It is closed already.";
  - refused before the first sync: "The work order has not been read yet.";
  - for a duplicate: "Name the ticket it duplicates.", "#n cannot
    duplicate itself.", "There is no ticket #m here."; another reason with
    `of`: "Only a duplicate names another ticket."; a longer note: "A note
    is at most 2000 characters.";
  - a held ticket may be closed, and one in review too. Its open pull
    request is left as it is, and the answer says so.

  As the person, with their token, the workshop posts one comment:
  "Duplicate of #m." first for a duplicate, then the note when there is
  one, then "<login> closed this as completed." (or "as not planned", or
  "as a duplicate of #m"). It takes off `tehas:ready`, `tehas:blocked`,
  `tehas:plan` and `tehas:refine`, so the ticket does not start on its
  own if someone reopens it, and closes the issue with GitHub's state
  reason. A tracker that refuses "duplicate" as a reason gets
  "not_planned", and the comment still names the ticket it duplicates.
  The queue's view holds open issues only, so the next sync leaves the
  ticket out. The answer is 200 with the ticket's view and `said`, such
  as "#433 is closed as not planned. Its pull request #512 stays open."
  The view's `actions` ends with `{"kind": "close", "text": "Close",
  "enabled", "why", "reasons": ["completed", "not_planned", "duplicate"]}`,
  greyed out with the rule's sentence when it may not be closed now. The
  assistant never proposes a close: the person chooses it, with its
  reason.
- **Add to the ticket.** tehas's Refine reads a ticket's title and text,
  never its comments, so a point settled only in a person's chat with
  Obeya's helper would never reach it. Obeya's press "Add to the ticket"
  adds it to the text through the workshop's
  `POST /obeya/f/<f>/ticket/<n>/text {"append": "<point>"}`, as the
  person, with their own token. The answer is `{"ok": true, "url"}`, or
  `{"error"}` with a sentence: 400 for a point that is empty or longer than
  500 characters, 409 while the ticket is frozen
  (A13: being planned or built, or an epic, or a part of one, with a part
  being planned or built), before the first sync, or when the ticket is
  closed, and 403 and 401 as the other routes. The point is made one line
  and added as a bullet under the heading `## Agreed in the chat`: after
  the last line of that section where the heading is there, else with the
  heading at the end of the text, once. A heading inside a code block is
  not one, a code block left open at the end is closed before the point,
  and nothing of the existing text changes but white space at its very
  end. Points pressed at once are written one after the other, each on
  the text the one before left. The title stays. The workshop reads the issue afresh with the
  person's token and writes it through the wizard's change code
  (`wizard_api::append`), with a change's checks: the person filed it or
  may triage it, and no cycle, planning turn or refresh runs on it. It
  posts no comment and notes the change, as a change does. The text
  changed, so an earlier go-ahead ends, as tehas treats any change of the
  text; Obeya says so when it offers the press. Obeya shows the exact
  point before the press, and nothing is written without it.

## The history

One row per change: the ticket, the state before and after, the source (a
label and who set it, an action on the page and who made it, the factory) and
the time. The ticket page shows it as the timeline, beside millwright's
actions (`crates/foreman/src/activity.rs`) and the factory's history.

## Storage

New tables in foreman's store (`crates/foreman/src/store.rs`), keyed by
factory and issue: the current state, holds, and the history. An older store
opens and gains them. The builder names the tables and columns.

## Left to the builder

- The exact state names shown on the pages, in plain words.
- The table layout and how often the state is re-read from GitHub, within
  foreman's existing sync.
- The wording of the hold, release and decision comments, which must stand on
  their own for someone reading GitHub without industry.

## Related

- #398, the ticket page and its chat, built on this.
- `docs/specs/2026-10-29-millwright-chat.md`, the queue rule.
- tehas-obeya `docs/specs/2026-11-18-obeya.md`: Obeya, its words for the
  milestones and its presses on a ticket.
