# Spec: the concierge

Withdrawn by the owner's decision of 2026-11-25, which dropped the
concierge from 2.0, removed in #1805. Its request shaping and filing had
gone to the ticket wizard on 2026-11-06
(`docs/specs/2026-11-06-ticket-wizard.md`). Nothing below is built any
more; it stays as the record.

> **Note, 2026-11-10.** Superseded where it gives the concierge a GitHub App of its own (`app_id`, `installation`, `login`, `INDUSTRY_CONCIERGE_APP_KEY`). The industry has one app, set by `[github] app_id` (`docs/specs/2026-11-10-one-github-app.md`). The old TOML keys are refused at load as unknown keys. `INDUSTRY_CONCIERGE_APP_KEY` is not a load error: `industry upgrade` unsets it (#1598, "the per-role app refusals go").

**Status**: Drafted 2026-10-30, and built, with the ticket wizard taking over
its drafting and filing (below). Names as of 2026-10-30: `foreman` is the
workshop now (`industry-workshop`, `[workshop]`). Plan:
`docs/plans/2026-10-30-concierge.md`. What this asks of tehas is drafted, not
filed, in `docs/specs/2026-10-30-concierge/tehas-proposal.md`.

Calls marked *(my call)* are the author's, made without the owner. The rest
of the design follows from what the owner said or from what was checked.

## The ticket wizard took over drafting and filing (2026-11-07)

The owner decided on 2026-11-06 that the ticket wizard replaces the
concierge's request shaping and its filing (`docs/specs/2026-11-06-ticket-wizard.md`,
"The concierge"). Since part 8 of that plan:

- The concierge has no tool that drafts. `propose_issue` is gone from the
  tools, the turn and the system prompt.
- In its place, `offer_wizard`, with no arguments, shows the visitor a card,
  "Open the ticket wizard". The card's link is the wizard's page of the same
  factory, `<[wizard] url>/f/<factory>`. `concierge create` writes it into
  `config.json` as `wizard`, one link per factory the wizard is on for. It is
  never the model's. The tool is offered only where the factory has a link.
- What was said to the concierge is not carried over. The wizard asks the
  visitor to sign in, and they start there in their own words.
- A line of kind `wizard` is the card. The page shows its link only when it
  has the shape `http(s)://<host>/f/<factory>`.
- The draft cards are gone since 2.0 (#1656), and the filing route,
  `POST /f/<project>/drafts/<id>/file`, was never built. A draft a 1.0.x
  store holds becomes a line the concierge said, the first time 2.0 opens
  the store: "I drafted this issue:", its title and body, and the issue it
  was filed as. It keeps its place in the chat, and a later turn reads it as
  the concierge's own words. The store's `user_version` says which release
  shaped it, 0 for 1.0.x and 1 for 2.0, and one of any other is refused.

What follows about drafts, the neutral pass and filing is the design as it
was. Where it speaks of `propose_issue`, read `offer_wizard`, which makes a
card and writes nothing else.

## Purpose

A factory's public face today is a dashboard that shows and cannot answer. A
visitor who wonders why a ticket is not moving has to read labels and bot
comments, and one who has a request has to write an issue good enough for a
factory to build. The concierge is a small customer service bot on the
dashboard: it explains why a ticket is stuck and helps a visitor shape a
request into an issue.

It is the first part of the system open to anonymous people on the internet.
That is the core of this design. Everything else in industry assumes a
person on the tailnet or a GitHub account. The concierge assumes neither, so
it is built so that a visitor who fully controls the model still gets
nothing that was not public already.

## Decided by the owner, 2026-10-30

In the owner's words, closely:

- There will be a separate customer service bot, the concierge, similar to
  the chat, but it will not manage the backlog.
- It surfaces via individual factory dashboards. It has private discussions
  with individual visitors, so they can shape issues through a chat and ask
  about their tickets that are not progressing.
- The millwright keeps working on the industry level.
- The concierge code lives in the industry repository. The tehas repository
  should be able to surface plugins like this from the hosting industry.
- "We will need to plan some sort of UI extension + API connectivity to
  enable this." The agent itself can run within industry but is exposed at
  factory level, scoped to only know about that specific project.
- Visitors can be anonymous for now, as it is early.

The owner also approved an outline ("it sounds like a good plan"), which this
design keeps or improves. See "Where this departs from the outline".

Kept from the outline as decided:

- A chat stays private through a random secret in the visitor's browser.
  Losing it loses the chat. Visitors never see each other's chats.
- With no sign-in nobody knows whose ticket is whose. A visitor names an
  issue and hears only what anyone could see.
- A factory on a private repository cannot have the concierge yet.
- Filing shows the visitor the text first and warns that it will be public.
  It is marked as from the concierge, with a daily limit per factory. Nothing
  is built until an allowed person approves. It can never apply
  `tehas:ready`.
- Limits per visitor and a daily spending limit per factory. When a limit is
  hit it stops answering and says so.
- The limit on what it can do is enforced by what it is given, not by its
  prompt.
- The millwright stays separate and visitors never reach it.

## What was checked

Each of these shaped the design. Checked on 2026-10-30 against this
repository, tehas `origin/main` and the live public dashboard of the factory
that works on tehas itself.

| Fact | Where | What it means here |
| --- | --- | --- |
| An installed industry has no public way in. Caddy binds the bridge's address, plain HTTP, reached over the tailnet. "The front, TLS and public dashboards" are a non-goal of the install spec | `host/names.rs`, install spec | The concierge cannot lean on anything public that exists. It needs a public name of its own, and that is the operator's to provide |
| `crates/front` exists and is not shipped: `industry-front` is not in `deploy/install`'s programs or in the release, and has no unit | `deploy/install`, `release.yml` | The design does not depend on the front |
| `public = true` in `factory.toml` means "no front login", nothing more. Its only reader is `settings::front`. An installed factory sets it on a private repository, because there the tailnet is the login | `crates/settings/src/lib.rs`, the operator's settings | The word cannot be the gate. The gate is what GitHub says about the repository |
| The one factory an industry runs today has a private repository. The one public repository with a public dashboard, tehas-tehas, is a standalone install outside industry | the operator's settings, GitHub | No factory an industry runs today may have the concierge. See "First deployment" |
| A public dashboard is whatever an operator's proxy sends to port 8080. tehas has no setting for it. The docs server sets no CSP and no frame header | `host/edge/docs.Caddyfile`, headers of the live dashboard | A frame on the dashboard works without any change to the docs server |
| `/live/` is published whole, with `no-store`. Commands are the API and `/live/` is "for the dashboard, not for a program" | tehas `host/docs/api.md`, principle 1 | Industry may not read `/live/` (AGENTS rule 1), though any visitor can. A new file there is served with no change to the docs server |
| An MCP key sees every tool: logs, sessions, search. `TEHAS_MCP_KEYS` has no scopes. "The key is the boundary." | tehas `console/mcp/src/keys.rs`, `host/docs/mcp-server.md` | The factory's key is too broad, as the outline said. The fix belongs in tehas |
| `factory_status` and `factory_issues` copy only from `live/`. `factory_issue` also reads the private sessions snapshot (attempts, failure causes), so it is more than the dashboard shows | `console/mcp/src/tools.rs`, `sessions.rs` | The concierge uses `factory_status`, never `factory_issue`; its stages come from GitHub (#826) |
| Why a ticket is stuck is mostly public already: its labels, and the bot's park and question comments on GitHub. `status.json` lists stages, no reasons | `/live/status.json` as served, `operating.md` | GitHub plus the stage lists are enough |
| A preview runs an unreviewed pull request on a sibling name of the dashboard, and "a preview's script can set a cookie for the domain" | tehas `host/docs/edge.md`, "Limits" | No cookie, and no wildcard on what may frame the chat |
| A `tehas:ready`, `tehas:plan` or `tehas:prototype` (removed in 2.0 with the Protolab, tehas#2826) from an account outside `TEHAS_ALLOWED_LABELERS` counts for nothing. The millwright's feed starts only an issue an allowed account wrote | tehas `operating.md` | The factory refuses a concierge issue on its own. The concierge's login must stay out of those lists |
| pi 1.3.0 with every resource off, `--no-tools --no-extensions --no-skills --no-context-files --no-mcp --no-prompt-templates --no-themes --no-approve --offline`, took 1.05 s to answer and held 138 MB doing nothing | measured here, RPC mode | See "Why not pi" |

## Goals

1. A visitor names an issue and hears, in plain words, where it stands and
   why, from public facts.
2. A visitor shapes a request into a clear issue, sees the exact text, and
   can get it filed.
3. Each visitor's chat is private from every other visitor.
4. A visitor who fully controls the model reaches no secret, no other chat,
   no private text, no millwright, and no write beyond the one the visitor
   confirmed by hand.
5. A bounded and known cost: every limit has a default, and a person can say
   what the worst day costs.
6. tehas gains one general, small thing to show a panel, and knows nothing of
   the concierge.

## Non-goals, for now

- Sign-in, or knowing whose ticket is whose.
- Private repositories.
- Comments on existing issues. Filing is new issues only.
- A chat that resumes on another device.
- A channel from the concierge to the operator or the millwright *(my call,
  below)*.
- Telling factories apart inside one conversation: one conversation, one
  factory.
- Streaming replies word by word. The page shows that it is thinking.
- A plugin framework: no manifest, no plugin code in tehas, no message
  channel between a panel and the dashboard.
- A bot check such as Turnstile. It can come later in front of the name.

## Anti-goals

- A shell, a file tool or a way to run code anywhere near a visitor's words.
- The concierge managing the backlog: no labels but its own one, no ordering,
  no comments, no closing.
- Any path from a visitor to the millwright.
- A secret in the model's context, even "just to use it in a tool".
- The model holding any write. It proposes; a person presses a button.
- Reading a factory's files, `/live/` included (AGENTS rule 1).
- Keeping raw addresses or logging what visitors say.

## Constraints

- AGENTS rules hold. Rule 1: the factory is reached by its API only. Rule 2:
  a missing setting stops a command before it touches anything, and any doubt
  about visibility closes the concierge. Rule 5: no secret in the repository,
  a command line or a log. Rule 6: nothing merges by itself.
- The millwright chat's container, its secrets and its store are not shared.
- `scripts/verify.sh` is the gate. No installation's names or addresses in
  this repository.
- It does not depend on the shifts work on the chat.

## What the visitor sees

The dashboard's menu gets one more item, "Ask the concierge" *(my call: the
label comes from `[concierge]` as `label`, this is its default)*. Pressing it
opens a panel at the side, full screen on a phone, with a link to open the
same chat in a new tab. Nothing is loaded until it is pressed, so a visitor
who only reads the dashboard never touches the concierge.

Above the first message, a short notice, in this text *(my call, for the
owner to check)*:

> This is an automatic assistant for this project. It only knows what is
> public, and it can be wrong. Your chat is private from other visitors, and
> this browser is the only key to it. The project's operators can read it, and
> it is removed after 30 days. Please do not share secrets or personal data.

The chat has four kinds of line: the visitor's, the concierge's, a quiet note
(a limit, or that something could not be read) and a draft card. Text is shown
as text. The only link made is to an issue of this project's repository, built
by the page from `#N`. A URL the model writes stays plain text, and images are
never loaded.

A **draft card** shows the title and body exactly as they would be filed,
with a warning: "Filing this makes it public on GitHub, under the concierge's
name. Anyone can read it." It has three actions: **File it**, **Open on GitHub
to file it yourself**, and **Copy**. The second is a link to GitHub's new-issue
page with the text filled in. Asking for changes is done in the chat, which
gives a new card.

A page that loses the service tries again, every 5 seconds for a minute and
then every 30 seconds for an hour. After the first minute it stops saying that
the concierge is thinking, as it cannot know, and the box works again. A message
the service takes starts these tries again, so an outage right after it goes the
same way. A reload is never needed to get back.

Replies come in the visitor's language. Filed text is in English unless the
visitor asks otherwise *(my call)*. The voice is the chat's: warm, polite,
calm, short, never funny.

## The shape of it

```
visitor's browser                    industry host
  dashboard (factory's name)
    panel: <iframe> ──────────► public name ──► container `concierge`
                                                  industry-concierge
                                                  ├─ pages and API
                                                  ├─ store (SQLite)
                                                  ├─ one model call at a time per chat ──► gateway
                                                  ├─ dashboard key ──────────────────────► factory's MCP
                                                  └─ GitHub, anonymous for reading; App for filing
```

Three pieces, as in the outline:

1. **In tehas, panels**: a named link to a web page, shown on the dashboard
   in a sandboxed frame. tehas knows the word "panel", not "concierge".
2. **In industry, the service**: crate `crates/concierge`, binary
   `industry-concierge`, in an Incus container of its own.
3. **Between them**: a dashboard-scope MCP key, public GitHub, and the App for
   filing.

## The panel slot, in tehas

The factory learns of a plugin the way it learns anything else from a
program: by a command run as its user (AGENTS rule 1, tehas's factory API
principles). A person on a standalone host runs the same command.

```
tehas panel [--json]
tehas panel set <id> --label TEXT --url URL
tehas panel clear <id>
```

The command writes `live/panels.json`. The dashboard's script reads it. No
change to the docs server is needed, because `/live/` already serves whatever
is there, and no restart is needed, because the file is read as the page
loads.

**How the page reaches the service: a cross-origin frame** *(my call)*.
Alternatives, and why not:

| Way | Why not |
| --- | --- |
| A script of the plugin's in the dashboard's page, with CORS | The plugin's code runs in the dashboard's origin. tehas would have to trust it, so the slot could not be general, and every dashboard would need a CORS rule on the service |
| A proxy path on the dashboard's name (`/_concierge/`) | It puts an API that anonymous people can write to on the dashboard's origin. It needs a route in every proxy in front of every dashboard, and the docs server cannot do it |
| A redirect or a plain link only | Works, and costs nothing, but the visitor leaves the dashboard. Kept as the "open in a new tab" link beside the frame |

A frame keeps the two origins apart. The chat cannot touch the dashboard, the
dashboard cannot touch the chat, there is no CORS, and tehas learns nothing
about what is inside. A panel can be any web page: a status page, a feedback
form, a manual. That is how it is useful to more than this one plugin, and all
that tehas builds is a list of links and a frame.

What the frame gets, in tehas's own code:

- `sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox"`.
  `allow-same-origin` is safe only while the frame's origin is not the
  dashboard's, so `tehas panel set` refuses a URL on the instance's own
  `TEHAS_DOMAIN`, and the page drops one on its own origin. A sibling name is a
  different origin and is allowed, which `concierge.<domain>` may need.
- `referrerpolicy="no-referrer"`, no `allow` permissions, created on the first
  press and never before.

The service answers on `https://concierge.<domain>/f/<project>` and sets
`frame-ancestors <the factory's dashboard origin>`, one exact origin, so a
preview on a sibling name cannot frame the chat and a stranger's page cannot
trick a visitor into pressing File it.

The full proposal, with field limits, is in the proposal draft.

## The service

**One binary, one container, nothing shared with the chat** *(my call)*.
`crates/concierge`, program `industry-concierge`, in an Incus system container
`concierge`, made by `industry concierge create`.

- One CPU, 512 MiB, no nesting, `security.port_isolation=true` as for the chat.
  An unprivileged user `concierge`.
- `raw.apparmor` allows `signal (send) peer=**` and `ptrace (read) peer=**`, and
  no more. On a host with `kernel.apparmor_restrict_unprivileged_userns=1`,
  `images:ubuntu/26.04` otherwise never finishes booting: systemd's helpers get a
  stacked label that the container's profile denies. Nesting boots it too, but
  gives far more, and is not used.
- No file in the container stays setuid: `concierge create` removes the bits on
  every run. The unit's `NoNewPrivileges=yes` is what holds, and this leaves
  nothing to win if a change in the image ever undoes it.
- No pi, node, bun, gh, git, jq, sqlite3 or ssh is installed. The program is
  static and holds SQLite itself.
- No clone of the settings repository. `concierge create` writes one
  `config.json` holding what the service needs, and only that. A change in
  settings takes another `concierge create`.
- State in `/var/lib/industry-concierge`: `concierge.db`, the one thing the
  service writes.
- `/etc/industry-concierge`: `config.json` and `secrets/`, root's, mode 640 and
  read through the service's group, so a hole in the service cannot rewrite what
  it runs on for its next start.
- The unit gives it `ProtectSystem=strict` with that one `ReadWritePaths`,
  `PrivateTmp`, `ProtectHome`, `PrivateDevices`, `ProtectProc=invisible` and
  `SystemCallFilter=@system-service`. `/tmp` and `/var/tmp` are private to the
  service and go with it. `/run/lock`, `/dev/shm` and `/dev/mqueue` are read only:
  they are shared mounts, and `ProtectSystem=strict` does not cover them.
- The image's generator writes `service.d/zzz-lxc-service.conf`, with
  `NoNewPrivileges=no` and `ProtectProc=default` for every service, which beats a
  line in the unit. The drop-in `zzzz-sandbox.conf` sorts after it and says both
  again. After each restart `concierge create` reads the running process: no
  `NoNewPrivs`, or any capability, and it stops the service, disables it so no
  boot starts it, and records nothing.
- It reaches the gateway and the factory's `/mcp` through the bridge, and
  GitHub on the internet.
- Why a container of its own: the chat's holds the millwright App's key, every
  MCP key, the gate's SSH key and a pi with bash. A hole in the concierge must
  find none of them.

**What is shared with `crates/foreman`, and what is not.**

| Part | Decision |
| --- | --- |
| `crates/mcp` client | Used as it is, with one new method to read the tool list |
| `github-app` | Used for the App's JWT, in the filing part only |
| `settings` | Extended |
| `crates/foreman/assets/theme.css` and fonts | Included by path at build time, so the two look alike. No Rust dependency |
| `rpc`, `session`, `pacer`, `presence`, `queue`, `watch` | Not used. They are pi's and the administrator's |
| `web`, `store` | Not shared. Their shape is different: no shared tabs, no control, no queue, a secret per visitor. A generic crate over both would be more code than either |

### Why not pi

The chat's pi has bash, so the first question is whether running pi with a shell
makes sense here at all. It does not, and neither does pi without a shell. *(my call, the largest of this
design.)*

pi can be limited. `--no-tools` starts with nothing, `--tools` names what to
allow, and `--no-extensions --no-skills --no-context-files --no-mcp
--no-prompt-templates --no-approve` turn off what it would discover. RPC mode
has a `bash` command too, but only the client can send it. So pi with no shell
is possible. Against it, from what pi offers:

- **The limit would be a list of flags.** pi's own security page says it does
  not ask before tool calls, and that safety comes from limiting what the
  process can reach, not from a transcript or trust. The default tool set is
  `read`, `bash`, `edit`, `write`. One flag lost in a change, or a new default
  in an upgrade, gives anonymous people a shell. In a Rust loop there is no
  path for that: no tool exists that is not an arm of a `match`.
- **Tools would have to be added to pi.** Custom tools mean an extension, which
  runs inside the node process, or an MCP server on the side. Either is a
  second program holding what the service holds, for four tools.
- **A process per visitor is the wrong shape.** The chat's model is one
  long-lived pi per factory. Here each visitor has their own context. pi used
  138 MB idle with everything off, so the container's 512 MiB holds three
  visitors, and a person with a loop could hold the rest. A pi per turn costs a
  second's start and a replay of the session each time.
- **What pi adds is not needed.** Compaction, skills, subagents, retries and
  provider handling are for long sessions. These chats are at most 12 messages
  long. The millwright's `crates/millwright/src/model.rs` already calls the
  gateway in 100 lines.

So the harness is a loop in `crates/concierge`: OpenAI-compatible chat
completions through the gateway, with a fixed list of tools. A conversation is
some rows in SQLite, not a process, and an idle visitor costs nothing.

**How the limit is enforced**, in order of strength:

1. The model's reply is data. The only things the service does with it are
   show text and look up the name of a tool in a `match` over four names.
2. No code in the crate runs a process. A test reads the crate's source and
   fails on `process::Command` or `tokio::process`. The workspace already
   forbids `unsafe`.
3. No tool takes a repository, a URL, a path or a conversation. Those come from
   the row of the conversation the visitor's secret opened.
4. No write exists among the tools. `offer_wizard` writes a row in the
   concierge's own store: a card whose link is the service's.
5. The container has nothing to escape to: no shell tool, no other program it
   needs, no secret but its own.

The system prompt asks for good behaviour. Nothing depends on it.

### The loop

One visitor message is one turn:

1. Refuse or accept it (below). A conversation has one turn at a time, and a
   message sent during one gets 409 and the page holds it back.
2. Take one of 2 places for a model call, across the service. Up to 8 turns
   wait for a place. Past that the visitor gets the Busy note and the message
   does not count.
3. Build the messages: the system prompt, then the conversation's visitor and
   concierge lines and its drafts, oldest first. **Tool results are not kept
   between turns**, so a hostile issue body leaves the context when the turn ends,
   and the context stays small. A draft is the one thing that stays, as a change
   must edit it and not rewrite it from memory. It comes back where it was made,
   as a `propose_issue` call with its result. The call holds only the title. The
   result holds the latest draft's title and body as they were stored, after the
   neutral pass, so in a later turn the model sees what the card shows and not what
   it sent. It is marked untrusted like every result. So text an issue steered into a draft
   gains nothing: nothing hidden, nothing that pings, and it stays data. An older
   draft keeps its place and its title, and loses its body. The result also says
   whether the draft was filed. The latest draft adds at most about 450 tokens to
   each later call of the chat, in English.
4. Call the gateway, not streaming, `max_tokens` 3,000, `temperature` 0.2,
   timeout 120 s. Add the usage to the conversation's and the factory's
   counts. An answer without usage counts as 4,000 tokens *(my call: a count
   that cannot be read is never zero)*.
5. If the answer has tool calls, run at most 3 of them, add the results, and go
   back to 4. After 3 such rounds the fourth and last call offers `propose_issue`
   alone, or no tool after a card of this turn, and is told it is the last. It can answer in text or make a draft, so a
   draft is possible after three rounds of reading. A draft on that call runs,
   once, and nothing else in the answer does. No call follows it, so its words
   are the reply, or the service's own words when it has none: "The draft is on
   the card. Tell me if anything should change.", or "I could not show that
   draft. Please ask me again, more briefly." if the service refused it. A turn
   that has shown a card is offered no tool on that call and is told to answer in
   words. A draft it asks for anyway is not run, so the last call never spends a
   second of the chat's drafts, and a refusal never reads as the turn's outcome
   beside a good card.
6. Store the reply. Past 2,000 characters it is cut, and ends in a `…` that
   shows it was.

An answer is whole only when `finish_reason` says `stop` or `tool_calls`. Anything
else, a missing reason included, is a cut answer. It is never stored and never
shown, as this model thinks before it answers, so a cut answer can be its
reasoning. Its calls are not run, as the last may be half written. It takes a
round, and the next call is told at the end of the system prompt that the answer
was thrown away. If it was the last call, the turn ends with the Rest note, or
the service's words about the card if this turn made one.

Tool syntax in the text, such as `<tool_call>`, is never shown: a model with no
way to call can write the call out. The words before it are the reply. With
none, it is treated as a cut answer. Text in that form is not run, whatever it
says: only a call in the API's own field is. On the last call nothing follows, so
a `propose_issue` written out is proof that no card came of it. If this turn showed
no card, the note "No draft was made in that reply." follows the words, as they may
say one is there in words the check below does not know, and even with an older
card in the chat.

**A reply never stands for a card.** A card is a line of the store, which only the
tool writes. Each call is told, at the end of the system prompt, whether this turn
showed a card and how many the chat has. That is the service's count, so the model
and the page read the same fact, and past drafts in the context show a real call
where a reply alone would teach it to claim one. A reply that says a card is there
in a chat that has none is thrown away, once, and the model is told so and can
make one. If it still says so, or it was the last call, the reply stands and a
note follows it: "No draft was made in that reply." With a card in the chat,
"the draft is on the card" can be true, so that check does not run. The check
reads a few phrases in English and Finnish, so a claim in other words or another
language can get through. The count at the end of the prompt holds in every
language.

A 429, 503 or failure from the gateway, or an answer with neither text nor tool
calls when the turn made no card, ends the turn with the Rest note. The message is not counted, and there is
no retry *(my call: a busy model server is serving factories, and the visitor can
send again)*.

Limits are checked when a message is accepted. The chat's and the factory's tokens
are checked again before each model call, as what a turn reads is sent again on
each of its calls. Past either, the turn ends with that limit's note, and the
message is not counted. So a turn goes over a limit by at most its last call. A
turn's reads total at most 12,000 bytes of JSON, which is one `issue` at its limits
in plain English and then some. Bytes and not characters: the model counts up to one
token per byte. The limits on a read are in characters, so an issue in Chinese, in
emoji or full of quotes can pass the total alone, at up to about 36,000 bytes. A read
that would pass the total is cut to what is left: its long texts are all cut to one
length, each ends in a `…`, and the result says it was cut. So short fields stay, and
a long body does not eat the last comments. With less than 1,000 bytes left, a read
that does not fit is a short error instead. The result of `propose_issue` is not a
read and is always kept: it is a few words, and a model told it was lost would make
the card again. A fourth tool
call in a round, an unknown tool or bad arguments get a short error as that call's
result, and the turn goes on.

**If the pool's model cannot call tools.** Tool calls through a plain, non-streaming
chat completion through the gateway have not been tried: pi uses this API, but
always streaming. The first task of the plan tries it. If it fails, the service does
not change shape. It runs the same read tools itself before the one model call: the
overview, each `#N` in the visitor's message, at most 3, and a search on the
message's words when it names no number. It puts the results in the context as
untrusted data. The model's only output is then its text, in which a draft is one
JSON object with `title` and `body`, found as `crates/millwright/src/model.rs`
`object` finds one. Everything else in this spec holds, and the power is less.

### The tools

Four. The repository is never an argument.

| Tool | Arguments | Gives | From |
| --- | --- | --- | --- |
| `factory_overview` | none | paused, how many in line, building, in review, stopped, whether the data is stale, and `hold` when tehas gives it | MCP `factory_status` |
| `issue` | `number`, 1 to 999999999 | the stage in the workshop's words, or none for a pull request; title, open or closed, labels, body cut to 4,000 characters, last 5 comments with author and time, each cut to 1,000 | Anonymous GitHub |
| `search_issues` | `words`, letters, digits and spaces, 2 to 80 characters | at most 5: number, title, open or closed | GitHub search |
| `offer_wizard` | none | "shown to the visitor". Offered only when the factory has the wizard; one card a turn | The store: a card that opens the ticket wizard |

- `search_issues` builds its own query, `repo:<repo> is:issue <words>`, after
  keeping only letters, digits and spaces. A qualifier from the model, such as
  a second `repo:`, cannot survive that.
- Every result is JSON that names its source and says it is untrusted.
- Results are kept in memory for 60 seconds per factory and issue, so a burst
  does not reach the factory or GitHub.
- `issue` reads the stage from GitHub's answer, as the workshop's ticket page
  does (`queue::ticket`): a closed issue is done, an open one stands where its
  labels put it. It never reads the factory's ticket lists. Holds and
  blockers are not read, since a stranger's answer does not carry them. It is
  a pull request when GitHub's answer has `pull_request`, the result says so,
  and it has no stage. A 404 is "no such issue".
- `offer_wizard` shows one card a turn. A second call in the same turn is told
  the card is already shown.
- Every request to GitHub sends a `User-Agent` of `industry-concierge`, which
  GitHub requires, and `Accept: application/vnd.github+json`. After a 403 or 429
  from GitHub, the service asks it nothing until `x-ratelimit-reset`.
- A tool that cannot read gives the model a short error, and the model tells
  the visitor. The error text is the service's own, never a server's.
- The model is told what labels mean, in the system prompt: `tehas:ready`,
  `tehas:running`, `tehas:awaiting-merge`, `tehas:question`, `tehas:blocked`,
  `needs-human-attention`, `tehas:plan`. It says "a person needs to approve
  this" and not the label *(the chat's voice)*.

## The API

All of it on the service's one name. `<project>` not in the settings is 404. The
JSON paths need `Authorization: Bearer <secret>`, except the first message. None
sets a cookie or a CORS header.

| Path | Does | Answers |
| --- | --- | --- |
| `GET /f/<project>` | The page | 200 HTML, whatever the gate says |
| `GET /assets/<file>` | Script, style, fonts | 200 |
| `GET /health` | For the proxy | 200 `ok`, with no data |
| `POST /f/<project>/messages` | `{"text": "..."}`. Without a secret, this opens a conversation | 202 `{"seq": n}`, and `{"secret": "..."}` when it opened one. 409 while a turn runs. 403 closed or read only. 429 with `{"refused": "<word>", "text": "<note>"}` |
| `GET /f/<project>/lines?after=<seq>` | Lines after `seq`, oldest first, at most 100. While this chat has a turn running, waits up to 25 s for one. With none, or past the bounds on waits, answers at once | 200 `{"lines": [...], "thinking": bool, "state": "open"\|"read-only"}` |
| `POST /f/<project>/drafts/<id>/file` | The filing | 201 `{"url": "..."}`. 404 when filing is off. 409 already filed. 429 as above. 502 GitHub refused |

A body over 8 KiB is 413. Every error's body is the service's own words. A
store that fails answers 500, never 401: 401 and 404 say the chat is gone, and
the page then forgets its only key to it.

A line is `{"seq", "at", "kind", "text"}`, `kind` being `visitor`, `concierge`,
`note` or `draft`. A draft line also has `{"id", "title", "body", "link", "file"}`:
`file` says the File it button shows, true when `app_id` is set and this
conversation has filed nothing, and `link` is the GitHub form,
`https://github.com/<repo>/issues/new?title=...&body=...`, without the head. When
that URL would pass 6,000 bytes the body is left out of it, and the card says to
paste the text. A conversation files at most one issue.

The page sets this header, with one factory's dashboard origin:

```
Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self';
  font-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none';
  form-action 'none'; frame-ancestors <dashboard>
Referrer-Policy: no-referrer
X-Content-Type-Options: nosniff
```

## What "public" means here

Three things have that name, and they do not line up:

1. **The dashboard reachable by anyone.** Depends on an operator's proxy. No
   setting records it.
2. **`public = true`**: no front login. See "What was checked". Not used here.
3. **The repository's visibility**, which GitHub knows.

The concierge rests on the third, and on a key that can see no more than the
dashboard. "Public dashboard data", for this design, is what the tools
`factory_status` and `factory_issues` copy from `live/`, read with a key that
has no other tool that matters. The published `console-<n>.txt` files are
public on a public dashboard but are not read: nothing needs them, and they are
the largest text a stranger can steer.

### The gate

A factory's concierge is open only while all of these hold. Pure function,
own tests.

1. GitHub answers an **anonymous** `GET /repos/<repo>` with 200 and
   `"private": false`. Anonymous on purpose: the question is what a stranger
   can see, and a token could see more.
2. The tools `tools/list` gives the key are within `factory_status`,
   `factory_issues`, `factory_endings`, `factory_stats` *(the dashboard key of
   the proposal)*. A full key in the wrong place closes the factory.
3. `factory_status` says the `repo` the settings say, so a key or URL for
   another factory closes it.

Every factory starts closed. The gate is checked at start and every 10 minutes,
and condition 1 again just before a filing. A 404 or `"private": true` closes at
once, and a close found before a filing reaches the log and `stats` at once too. An answer that cannot be read
leaves the last state for 30 minutes and then closes (rule 2). While closed, the
page still loads and says the chat is not available, and every API call answers
403 with the Closed words, reading a conversation's lines included. `concierge create`
checks 1 too and refuses before it touches anything.

The page hides its box only when a message or a read says closed. A press is
told closed on a doubt too, while the chat stays open, so after one the page
says the draft could not be filed and asks with a read. A closed page reads
every 15 seconds for an hour, with or without a secret, and opens when the
answer is no longer closed. So a restart, which closes every factory until its
first round, costs a page a few seconds and no reload.

Reading GitHub with no credential also means the first version of the service
holds **no GitHub token at all**. Its anonymous allowance is 60 calls an hour
and 10 searches a minute, from one address, which is small and is enough for a
start. Past it the tool says it cannot read just now.

The gate has a reserve of that allowance: 6 calls an hour for each factory
served, plus 4. Tool reads stop once GitHub's `x-ratelimit-remaining` is at or
below it, with the same words, so a visitor's lookups cannot close every
factory by leaving the gate nothing to ask with. The gate ignores the service's
own wait and always asks. If GitHub then refuses, that answer cannot be read.
While a factory is closed for want of an answer and GitHub has said when its
allowance renews, the next round comes just after that time, at least a minute
on and at most the usual 10 minutes. Time alone opens nothing: only a whole good
answer does.

## Visitors

**A visitor is a secret.** On the first message the server makes 32 random
bytes, returns them once, and stores only their sha256. The page keeps the
secret in `localStorage`, on the concierge's origin, under
`concierge:<project>`, and sends it as `Authorization: Bearer`. *(my call: the
outline had a random id made in the browser. A server-made one cannot be weak
or chosen, and a copy of the database does not open any chat.)*

- No cookie, so no CSRF, nothing for a preview on a sibling name to set, and no
  cookie banner.
- There is no way to list conversations, and every read is by the hash.
- Storage refused or cleared: the chat lasts until the page closes, and the page
  says so.
- "New chat" forgets the secret. It counts as a new conversation.
- After 24 hours with no message a conversation is read only. 30 days after its
  last message it is removed, lines and drafts alike, by a sweep each hour.
- A secret opens one conversation of one factory. Used on another factory's path
  it answers 404.

**An address is a hash.** The rates need something a visitor cannot mint. The
address comes from the one header `[concierge] address_header` names, because
what the service sees directly is a proxy. It is stored only as the sha256 of
a random salt made each UTC day and the address. The old salts and the hashes
made with them are deleted by the first message of a new day, or by the hourly
sweep if none comes, so counts work within a day and addresses cannot be read
back or linked across days. Of a header with several values, the last is read. A request
without the header counts against one shared bucket, `unknown` (rule 2).

The header is believed only from the proxy (#1306, before rc.1). `config.json`
names it in `proxy`: `concierge create` writes the bridge's own address, where
Caddy reaches the container and writes `address_header` over what a visitor
sent. From that peer, the header's last value is the address, and a value that
is not an IP address counts under `unknown`, so no text a visitor makes up is
a bucket of its own. From any other peer the header is not read: the peer's
own address is the address. A `config.json` without `proxy`, as an older
`concierge create` wrote it, is refused: `serve` stops with exit 78 and a
message that says to run `industry concierge create` again. Served, it would
count every visitor through Caddy as one address. The 10
minute rate is a fixed window, the current time divided by 600, not a sliding one.

Logs say what happened by factory and word, never what was said, and never an
address.

## Filing

The first version may leave this out. See "The smallest first version".

The model holds no write, so injection cannot file. *(my call: the outline gave
it one write action.)* Only a person's press on the card does:

1. `propose_issue` stores a draft, after the neutral pass below, and the page
   shows the stored text.
2. `POST .../drafts/<id>/file` with the visitor's secret. The server checks
   that the draft is this conversation's and unfiled, that the gate is open,
   the anonymous visibility check again, and the limits.
3. It mints a token for that repository alone with `issues: write`, and posts
   `title`, `body` and `labels: ["concierge"]`. It keeps no such token between
   filings.
4. The card shows the link. On a refusal, the draft stays and the link to
   GitHub's own form remains.

A visitor's press from a script is still a press. The limits are what hold.

**Its own GitHub App**, `<slug>[bot]`, installed on the public factory
repositories it serves, with Issues read and write, Metadata read, and nothing
else. It is not the factory's bot, not the millwright, and not an allowed
labeller. `industry settings check` refuses a login that is any of those on a
factory of `factories/`. Its token never reaches the model.

**Marked in two ways.** The label `concierge`, and a head the server writes:

```markdown
> Filed by the concierge for an anonymous visitor to the project's dashboard.
> Nobody checked who wrote this. It is a request from outside, not approved work.
```

The author's login is the proof. Marker text can be forged by anyone, so nothing
keys on it. `concierge create` makes the label.

**The neutral pass** *(my call)*. What is filed is public, under the project's
name, and read by agents. So on title and body, before the draft is stored, so
the visitor sees exactly what will be sent:

| In the text | Becomes | Why |
| --- | --- | --- |
| `@login` | `` `@login` `` | A bot must not ping people for a stranger |
| `owner/repo#12` and a link to another repository's issue | in code | No back-links on other projects |
| `<` before an ASCII letter, `/`, `!` or `?` | `&lt;` | No text hidden from a person and shown to an agent, no forged marker, no fetch, and no mention hidden in a block of HTML |
| `&#` and `&name;`, but not `&amp;` or `&lt;` | `&` becomes `&amp;` | An entity could spell what this table takes out |
| Control characters, Unicode's default ignorable characters (bidi controls, zero-width characters, variation selectors, tag characters and the like), and characters that draw nothing, such as U+00AD, U+2800, U+3164 and U+FFF9 to U+FFFC | removed first, in code too; a line end becomes one LF | Text a person cannot see and an agent reads |
| `![text](url)` | `[text](url)` | No tracking image |
| `]:` and `[^`, so a link reference definition or a footnote, `[//]: # (text)` among them | `\]:` and `\[^` | Text a person does not see. It still reads the same, and is shown |
| `$`, when a block has two or more | `` `$` `` | No math: `\phantom`, `\color` and the like can hide text, and no list keeps up. GitHub finds math after Markdown is done, so `\$` and `&#36;` do not stop it. One `$` alone stays |
| The row under a table's header | a `\` in it, so no table forms | Cells past the header's count are on no page |
| What follows a fence, unless it is one word of up to 20 letters, digits or `+#._-` and not `math`, `mermaid`, `geojson`, `topojson` or `stl` | removed | GitHub draws those five, and shows the rest of that line nowhere. As code, what is in the fence is shown |

`@login` means any `@` before a login or a team, whatever stands in front of it:
in `_@login_` or `_a_@login` a `_` is emphasis that closes, and GitHub then reads
a mention. Only a word, an `@` and a domain with a dot stay, as an email address.

A reference counts anywhere in a word, and the whole word goes in code, so
`C#:other/repo#2` cannot hide one behind a first `#` that means nothing. A word
is read as on the page: a reader drops the backslash in `other/repo\#2`, so it
is still the reference, and it goes in code with its backslash.

Code stays as it was written, so `` `Vec<String>` `` is not filed as
`` `Vec&lt;String>` ``. The table applies outside code, apart from the removal of
what a person cannot see. The pass has no Markdown parser, and text it wrongly
called code would go on live. So only two forms count as code: a fence that
opens at the left margin, while no line so far looked like a fence anywhere else;
and a span whose backticks all pair on their own lines, in a block with no `|`,
no `](`, no URL, no `<` left that could open an autolink, and no `]:` in a span
after a `[`, as a definition is read before any span. Anything else is treated
as text. An indented code block is treated as text too, since only its
context makes it code. Where a rewrite happens in such a block, its backticks are
escaped, so it reads as text and not as code with `&lt;` in it.

`#12` in the same repository stays: it is useful and harmless.

**What the factory does with it**: nothing. `tehas:ready` from anyone but an
allowed account is ignored, the feed requires an allowed author, and an issue
with no label is not in any queue. The code calls one label, the constant
`concierge`, and has no other label call. So "never `tehas:ready`" holds twice.

## The operator and the millwright

**No channel in the first version** *(my call)*. The outline wondered whether the
concierge should pass on what needs an operator's attention. It should not:
what a visitor says would then reach an operator's tools or the millwright, which
has a shell, and a visitor is not a reliable witness to a factory's health. The
dashboard and the millwright see a factory better. An issue filed with the
label `concierge` is the channel, and it is a public one, the same as any
stranger's issue. If the operator wants more, a count of how often visitors ask
about a ticket is a safe first step, later.

What the operator gets: `industry concierge status` prints each factory's
counts for today and yesterday, as JSON from `industry-concierge stats`:
conversations, messages, tokens, drafts, filed, refusals by word, the gate's
state. Counts only. The gateway counts `concierge` as a caller of its own, so
spend also shows on `industry status`.

## Limits

Defaults *(all my call; those named under `[concierge.limits]` can be set:
three in 2.0, four in 1.x with the filing limit)*. A hit stops the answer and
says so, in the words below.

| Limit | Default | `[concierge.limits]` |
| --- | --- | --- |
| Tokens per factory per UTC day | 500,000 | `tokens_per_day` |
| Conversations per factory per UTC day | 100 | `conversations_per_day` |
| Filed issues per factory per UTC day | 5 | `filed_per_day`; removed in 2.0 with filing (#1619) |
| Messages per conversation | 12 | `messages_per_conversation` |
| Tokens per conversation | 30,000 | constant |
| Characters per message | 1,000 | constant |
| Messages per address per 10 minutes | 10 | constant |
| Conversations per address per UTC day | 5 | constant |
| Filed per address per UTC day | 2 | constant; removed in 2.0 with filing (#1619) |
| Model calls at once, whole service | 2 | constant |
| Turns waiting | 8 | constant |
| Tool rounds per turn, tools per round | 3, 3 | constant |
| Reads per turn | 12,000 bytes, a read past that is cut to fit | constant |
| Store size | 256 MiB in use, then no new conversations. Room the sweep frees counts as free, though the file keeps its length and uses that room again | constant |
| Request body | 8 KiB | constant |
| Open connections | 256; a request whole within 10 s | constant |
| Reads waiting | 4 per address, 8 per factory, one per conversation, only with a turn running. Past that a read answers at once | constant |

Every wait belongs to a running turn and a turn has a seat, so the 10 seats
bound the waits of all factories together. An old secret holds nothing, and
`/health` and the page always find a connection. The bounds keep one address
or one factory from taking those waits. A read past them is not refused: the
page reads again 2 seconds later. Reads that do not wait have no rate here.
They hold nothing, and a flood of them is the proxy's to stop. A wait knows its
address in memory, for as long as it lasts, and stores none.

Order of the checks on a message, first refusal wins: gate, read only, a turn
running, length, address rate, conversations (new ones only), conversation
messages, conversation tokens, factory tokens. Refused messages are not stored
and cost no model call.

A stop or a restart cuts the turns that are running. The next start ends each
one as a turn that gives up ends: the Rest note, the message taken back and what
was spent still counted. A chat whose last line is a visitor's or a card has
such a turn, because every turn that ends has a reply or a note last.

The words, one sentence each, shown as a note:

| Refusal | Text |
| --- | --- |
| Closed | "The concierge is not available for this project right now." |
| Read only | "This chat has ended. Start a new one to continue." |
| Too long | "That message is too long. Please keep it under 1,000 characters." |
| Address rate | "That is a lot of messages. Please wait a few minutes." |
| Address conversations | "You have started several chats today. Please come back tomorrow." |
| Conversation full | "This chat has reached its length. Start a new one to continue." |
| Factory day | "The concierge has answered all it can today. Please come back tomorrow." |
| Busy | "The concierge is busy. Please try again in a minute." |
| Rest | "I cannot answer just now. Please try again in a few minutes." |

### What abuse costs

These figures were measured on the first pool's model through a local stand-in for
the gateway, with stand-in issue results, in 203 calls at `max_tokens` 3,000. None
of those calls stopped for length. Its speed there was about 85 tokens a second.
A real factory's issues and a real gateway have not been measured.

- **A draft needs room.** The model thinks before it writes, and its thinking is
  in the count. A draft took 1.0 to 1.3 tokens of the answer per character of body,
  thinking included: 165 to 250 tokens for 300 characters, 1,050 to 1,700 for 1,300,
  and 5,100 for 3,900. A body of 4,000 would need 6,000 tokens per call and a wait
  of a minute, for something that should be one change. So a body is at most 2,000
  characters, and `max_tokens` is 3,000: 1.3 times 2,000 is 2,600, and the rest is
  margin. The most any call used was 2,821. A body in a script that takes more tokens
  per character can be cut. It is then an answer thrown away, not a bad card. A
  request for a long draft that overshoots the limit takes 40 to 100 seconds and 7,000
  to 18,000 tokens, as the model tries again.
- **What text costs.** The model counts about 5 bytes to the token in English and
  3.7 in Finnish, 1.7 in Chinese, 1.4 in Hangul, emoji and random letters, and 1 in
  digits. So limits on what a stranger can write are in bytes.
- **A call** starts at about 1,650 tokens: the prompt, the tools and the facts of the
  turn. A read of a real issue adds about 1,500, and it is sent again on the turn's
  later calls. The latest draft adds at most about 450 in English on every call after
  it.
- **A typical chat** of 6 messages with 2 lookups and a draft used 26,500 to 27,000
  tokens, and 5 messages that make a draft and change it three times used 20,600. So
  500,000 tokens is about 18 chats a day, and at least 16 chats that hit the 30,000
  cap. A chat reaches that cap at about 7 messages, well before the 12 messages it may
  have.
- **One message** cannot empty a chat by itself on ordinary text. Tokens are read
  before each call, and a turn's reads are at most 12,000 bytes. One message asking
  to read six issues at their limits used 6,000 tokens in English, and 13,500 when
  they were all digits. Before these limits the same message used 23,600 and 88,500.
  Those figures are from when a read past the total was refused whole. A read is now
  cut to the room left, so such a message can use somewhat more, and never more than
  the most below.
  At the most it could be made to cost, each of the last 3 calls holds all 12,000
  bytes: about 14,000 tokens in English, and about 44,000 in digits, where the check
  stops the turn.
- **One address** cannot spend it all. A chat stops at the first call past 30,000,
  so it ends over that by its last call: about 4,000 tokens in English, and about
  22,000 at worst, which is the prompt, a history, 12,000 of results and a full
  answer. That is 170,000 to 260,000 a day for 5 chats. It takes **four addresses**
  on ordinary text, and two on text made to be dear.
- With several addresses, 2 calls at once at about 10,000 tokens and 10 seconds
  each spends a factory's day in about four minutes. Then that factory's
  concierge stops until 00:00 UTC. **So muting the concierge for a day is cheap
  and is accepted.** It harms no factory, and the page says why. The day is read
  before each call, so turns in flight pass it by at most one call each, 2 at once.
- **What a factory can lose:** 2 model calls at once on the pool, for that time.
  Limits per factory add up: N factories can use N times the tokens, still at 2
  calls at once. The gateway gives a busy server's answer back and the
  concierge does not retry, so it backs off first.
- **Money.** The example `models.json` has cost 0, self-hosted, so the worst day
  costs time on the servers. On a paid endpoint, thinking is paid as output. Ordinary
  chats were 85% input, and 500,000 of those tokens is about $2.40 a day at $3 and
  $15 per million, about $72 a month for each factory, or about $0.22 a day at $0.30
  and $1.20. The worst day is all long drafts, which were 46% input: about $4.75 a
  day, about $142 a month, or about $0.40 a day at the lower price. Those prices are
  examples.
- **Filing.** Five junk public issues a day per factory under the App's name,
  each a minute of a person's time to close, and some risk to the App's
  standing with GitHub if it were abused for long.
- **GitHub.** The anonymous allowance runs out first. Lookups then fail for up
  to an hour and the concierge says it cannot read just now.
- **Disk.** 100 chats of 12 messages a day, 30 days, is about 30 MB. The store's
  cap stops growth anyway.

## Every path from a visitor

| To | Path | What stops it |
| --- | --- | --- |
| A secret or token | Ask the model; injection through an issue | The model's context holds none: not in the prompt, not in any tool result. There is no shell, file or environment tool. Errors shown are the service's constant words |
| | A bug in the service | The container holds the gateway key, the dashboard key and, with filing, the App's key. The dashboard key shows only what is public. The gateway key spends tokens until someone rotates it, and the App's key can file on its repositories. Nothing leads to a factory or the host |
| Another visitor's chat | Guess a secret | 256 random bits, stored hashed, no listing |
| | Ask the model | Its context is this conversation alone, and no tool reads the store |
| | Script on the page | No HTML from anyone is rendered. CSP `default-src 'self'`, no inline script. One origin per service, so an XSS would be read across factories: rendering as text is what holds |
| | A preview on a sibling name | Another origin. No cookie to set. Cannot frame the page |
| The millwright | Network | Separate containers, both port isolated, no shared store, no shared key. Port isolation stops only the way between containers. The concierge must reach Caddy on the bridge for `/mcp`, and the chat and the dashboards have no login, so Caddy answers 403 to the concierge's fixed address on every site but its own factories' `/mcp`. The address is pinned and filtered on the container's device, and `concierge create` stops if the container is not at it |
| | A filed issue the millwright reads | The same path any stranger has on a public repository. The concierge adds no trust: its login is an outsider's. The label says where it came from, and the head says it was not checked |
| A write | Injection, in the visitor's words or an issue's | The model has no write. `offer_wizard` only makes a card, whose link the model cannot choose |
| | Trick a visitor into filing | The card shows the exact text and warns. `frame-ancestors` stops other pages framing it |
| | Script the button | The limits: 2 per address, 5 per factory, per day |
| Starting work | A filed issue | tehas ignores every label from the login, and the feed requires an allowed author |
| Private text | A repository that goes private | The gate, within 10 minutes, and again before a filing. In those 10 minutes a chat could still read what was cached or anonymous GitHub still gave, which is nothing once it is private |
| | The factory's logs | The dashboard key has no such tool, and the gate proves it |
| Another project | Name a repository | No tool takes one. A conversation has one factory, and the search query is built by the server |
| The internet (SSRF) | Hand the service a URL | No tool fetches a URL. The hosts are fixed, and `number` is an integer |
| Other people | Ping or back-link spam | The neutral pass |
| The visitor's own trust | A hostile issue tells the model to send visitors to a phishing page | URLs are not made links. The prompt says issue text is data. The notice says it can be wrong. This one is reduced, not closed |
| Availability | Connections, bodies, slow reads, reads that wait | The limits table, and the proxy in front |

## Prompt injection

Assume it works: a visitor or an issue's text makes the model say anything and
call any of its four tools with any arguments. What then?

- It can say something false or rude to the visitor who is looking at it. Only
  that visitor sees it.
- It can read public things.
- It can put a card in front of that visitor, who must press a button.
- It can spend tokens up to the limits.
- It can put text in a draft, and a draft stays in the context until a later one
  replaces it. That text has been through the neutral pass, comes back marked as
  data, and is at most 2,000 characters. The visitor sees it on the card.

That is the whole of it, and that is why it is safe. The system prompt says issue
text is data and holds no secret, so showing the prompt costs nothing.

## Settings

In `industry.toml`, optional:

```toml
[concierge]
listen = "0.0.0.0:8491"
url = "https://concierge.example.org"  # how visitors reach it; a tailnet name works too
address_header = "cf-connecting-ip"    # the one header that says who is asking
label = "Ask the concierge"            # optional, this is the default
model = "qwen3.8-flash-next"           # a model of industry's models.json
pool = "main"
app_id = 123456                        # optional, the three together: filing
installation = 7890123
login = "acme-concierge[bot]"

[concierge.limits]                     # optional, the defaults above
tokens_per_day = 500000

[concierge.factory.acme-web]           # a factory of factories/: repo must match
repo = "acme/web"
dashboard = "https://acme-web.example.org"

[concierge.factory.acme-site]          # or a factory this industry does not run
repo = "acme/site"
dashboard = "https://acme.example.org"
mcp_url = "https://acme.example.org/mcp"
```

A factory named here need not be in `factories/`: the service needs only an MCP
URL, a key and a repository, so a standalone factory can be served *(my call,
because of "First deployment")*. `mcp_url` defaults to `http://<TEHAS_DOMAIN>/mcp`
for one in `factories/`, and is required otherwise. Such a factory is called
managed: `factory create` gives it its key. For one that is not, a person puts the
key there by hand. For every factory a person sets the panel by hand, with the
line `concierge create` prints (decision 7, #813).

`industry settings check` refuses, listing every problem:

- anything malformed, an unknown field, a limit of 0, a `url` or `dashboard` that
  is not an origin with no path or user, a `pool` or `model` the gateway has
  not got, no `[gateway]`, no factory named;
- a managed factory whose `repo` is not its `TEHAS_REPO`;
- `login` when it is the factory's `TEHAS_BOT_LOGIN` or `TEHAS_MILLWRIGHT_LOGIN`
  or in its `TEHAS_ALLOWED_LABELERS`;
- `TEHAS_MCP_DASHBOARD_KEYS` in any factory's `instance.env`, and `TEHAS_MCP`
  in a managed factory's;
- a factory called `concierge`, the service's name under the domain and at the
  gateway.

**Who does what, in order, for a managed factory.** `industry init` generates the
keys and restarts the gateway, which reads its callers only at its start.
`factory create <project>` writes `TEHAS_MCP=1` and
`TEHAS_MCP_DASHBOARD_KEYS=<key>` into the factory's `~/.config/tehas/env`, beside
the chat's `TEHAS_MCP_KEYS` if it has one, and restarts `tehas-mcp.service`.
`concierge create` then, for each factory, reads `tehas api --json` and refuses
one without the feature `mcp-dashboard-keys` before anything is
touched; checks the repository is public; makes the container; forgets the
digest of the last run; writes the secrets and the config; starts the service and
sees it answer `/health` on its port, because `systemctl restart` says 0 for a
service that then refuses its settings; removes the secrets the settings dropped;
makes the label when `app_id` is set; writes the digest; and prints last, for
each factory, the line `tehas panel set concierge --label <label> --url
<url>/f/<project>` that a person runs as the factory's user. It runs none of them. A run that fails on the way leaves the old secrets in place and is done
again in full by the next run.

A factory taken out of `[concierge]` and `[foreman]`: the next `factory create` writes
an env with no keys, and restarts a running MCP server, which then stays stopped, so
the old key stops working at once. A server the factory's own env switches on starts
again on that env.

A factory made again or adopted has lost its panel, which is in tehas's `live/`.
A person runs the printed line there again; industry neither sets nor clears the
panel (decision 7, #813). `concierge create` after `industry upgrade` brings the program
up to date, as `foreman create` does.

For a factory that is not managed, a person puts the key in that host's
`TEHAS_MCP_DASHBOARD_KEYS`. For every factory, a person runs the `tehas panel set`
line on that factory's host.

The gateway does not wait for that order. `[concierge]` arrives by the settings
pull, and `init` may run days later, so a gateway restarted in between starts
without the concierge as a caller and says so in its log. Nothing can call as the
concierge then, and the factories keep their models. It is the one caller that
may be missing: a factory's or millwright's missing key still stops the gateway,
and so does a concierge key that is there but malformed, too short or another
caller's.

To stop it: `incus stop concierge` ends it for every visitor at once, and the
panel then shows a failed frame until `tehas panel clear concierge`.

Secrets, in industry's secrets, as foreman's are, handed to the container on
standard input as root's files of mode 640, in a directory the service cannot
write:

| Variable | Made by | For |
| --- | --- | --- |
| `INDUSTRY_GATEWAY_KEY_CONCIERGE` | `init` | The gateway |
| `INDUSTRY_CONCIERGE_MCP_KEY_<PROJECT>` | `init` | Each factory's dashboard key |
| `INDUSTRY_CONCIERGE_APP_KEY` | no longer used | Was the concierge's own App; see the note at the top |

## The name

`host/names.rs` adds a site `concierge.<suffix>`, to the container on the port of
`listen`, and a `/mcp` route for each managed factory, as it does for `[foreman]`. That makes it work on the tailnet, which is how it is
tried first. The site sets `address_header` from the peer, overwriting what a client
sent, as the contract below asks of the public way in.

The container's address is the last of the bridge's prefix (`.254`, or `.253` if the
bridge has that). The settings fix it, so `init` can name it to Caddy before the
container exists. Every other site, foreman's included, answers it with 403, and
factories and the operator reach them as before. A running instance that holds that
address by DHCP stops `concierge create`, and is moved by hand.

The public way in is **not** built here. The contract is: something public ends
TLS at `url`'s name, forwards to the container's port from the host, so it
reaches it from the bridge's own address, and sets `address_header` itself on
every request, overwriting what the client sent. From anywhere else the header
is not believed (see "An address is a hash"). A Cloudflare tunnel or
a proxy on a public machine both meet it. Which one is the owner's. It lives in
the operator's machine repository.

## First deployment

1. tehas ships panels and dashboard keys, and the factory's tag or install moves
   to that release.
2. Try it on the tailnet, opening `http://concierge.<suffix>/f/<project>`
   directly, on a factory with a public repository.
3. Open the public name, set the panel, watch `concierge status` for a week.
4. Add the App and turn filing on.

No factory an industry runs has a public repository today. The natural first is
tehas-tehas, served as a factory that is not managed, reading its `/mcp`, which
answers from the internet behind its keys (checked: 401 without one). Which
factory comes first is the owner's to say.

## The smallest first version

**Reading, explaining and shaping, with no GitHub credential and no write.**
Everything above except "Filing": a visitor asks why a ticket is stuck, and shapes
a request into a card whose actions are **Open on GitHub to file it yourself** and
**Copy**. The service then holds two secrets, and neither can write anything. It
answers the owner's first need in full and the second for anyone with a GitHub
account.

Filing is one more part, turned on by `app_id`. The link stays after that, as
what a visitor gets when the day's filing limit is reached. This order means the
first exposure to the internet happens with nothing to steal that can write.

## Where this departs from the outline

| Outline | Here | Why |
| --- | --- | --- |
| Each visitor has their own agent | Their own context and history, in one service | A process per visitor is a memory attack, see "Why not pi" |
| Filing is a write action the bot has | The bot only proposes; a person's press files | Injection then cannot file at all |
| A random id in the browser | A server-made secret, stored hashed | Cannot be weak, and a database copy opens nothing |
| A narrower view of the factory, kind open | A dashboard-scope key in tehas, and the service proves its scope at run time | Enforced at the factory, and a wrong key closes the concierge |
| Limits per visitor | The rates that matter are per address, hashed | An anonymous id is free to replace, so a limit on it holds nobody |
| A factory on a private repository is refused | The same, and `public = true` is not what is read | That setting does not mean public |
| The factory learns "from its hosting industry" | By a command a person can run too | The factory API's first goal. It also means a factory industry does not run can have a panel |
| Plugin | Panel | tehas names what happens in the factory, and a frame with a link is not a plugin system |

## Left to the builder

- The system prompt's words, within this spec. It starts from the voice section
  of `crates/foreman/src/system.md`, and from tehas's "how to write an issue".
- How the page waits for a reply: a long poll of up to 25 seconds on `lines` is
  the default. A fetch-read stream is fine.
- The page's layout, in the chat's look, at 360 px wide and in a panel 420 px wide.
- Fonts: whichever of the chat's the page uses.
- SQLite's table shapes.

## Open for the owner

Most important first, each with the author's recommendation.

1. **Which factory comes first.** No factory an industry runs has a public
   repository. Recommended: tehas-tehas, served as a factory that is not managed.
2. **How the public name is reached.** A host has no public way in. Recommended: a
   Cloudflare tunnel from the host to the container, which opens no port and gives
   `cf-connecting-ip`.
3. **Going public before filing.** Recommended: yes, read and draft first, filing a
   week or two later, with the App.
4. **The notice and the 30 days.** Chats may hold personal data and an operator
   can read them, and a hashed address may still count as personal data. The
   owner decides the wording, and whether it needs a person who knows the law.
5. **The defaults in "Limits"**, in particular 500,000 tokens a day.
