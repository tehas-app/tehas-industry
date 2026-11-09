# The host bridge: industry's side

## Why

A person who opens a ticket from a factory's dashboard, or from industry's
own pages, lands on GitHub. Industry has a better page for a ticket: the
ticket page (spec `2026-11-05-ticket-state.md`, "The ticket page"), with the
state, the logbook and a chat. Today it lives on the chat site, and nothing
on a factory's dashboard can link to it.

tehas now has a contract for this: the host bridge (tehas
`docs/specs/2026-11-08-host-bridge.md`, merged as tehas PR #1787, and the
section "The host bridge" in tehas `host/docs/api.md` once built). A
factory's dashboard asks `/host/bridge.json` on its own origin. tehas answers
404 there, so a factory on its own is unchanged. A host that fronts the
domain answers instead, and the dashboard draws what it says natively.

Industry fronts every factory site named in `[workshop]`. This spec is what
industry answers, and the ticket page that moves onto each factory's domain.

The owner's direction (2026-11-08): tehas stays fully functional on its own;
under industry a factory natively gets more. Tickets open industry's ticket
page at the factory's own URL instead of GitHub. tehas without industry
keeps GitHub links. The public tehas repository describes only the bare
contract, so industry's features are not easy to clone from it: everything
about what industry puts on the bridge is written here, in this private
repository, and nowhere in tehas.

## Goals

- The ticket page at `http://<factory>.<suffix>/host/ticket/<n>`, for every
  factory in `[workshop]`, signed in with the person's industry session.
- `/host/bridge.json` on each such factory site, answering `ticketLink`, so
  the factory's dashboard links its tickets there.
- Industry's own pages (activity, achievements, Milestones, the chat's
  queue and waits) link tickets to the same URL.
- The ticket page links to the issue on GitHub.
- Later parts of the same bridge, designed here, built as their own
  tickets: notices and ticket notes.

## Non-goals

- Changing tehas. Everything below uses the contract as merged.
- The wizard's frame. It keeps framing the chat site's ticket page
  (`?frame=1`) until it is worth moving; the chat site keeps the ticket page
  as it is, so nothing breaks.
- The public way in. A front proxy an operator runs in front of a
  dashboard's public name is the operator's; `deploy/README.md` says what to
  route.

## Anti-goals

- A factory dashboard that breaks or shows less when the workshop is down.
  The bridge must fail to "no host", which tehas already handles.
- Private data on a public answer. `bridge.json` answers a visitor with no
  session only what anyone may see.
- A second sign-in. A person signed in to industry is signed in on every
  factory site, through the hand-off the chat site already uses.

## How it works

### 1. The route (industry host, `crates/industry/src/host/names.rs`)

Each factory site of a `[workshop]` factory gains a third handle, before the
dashboard's catch-all:

```
http://<factory>.<suffix> {
    handle /mcp { ... as today ... }
    handle /host/* {
        <refuse_bridge, as on the chat and industry sites>
        reverse_proxy <workshop container>:<[workshop] listen port>
    }
    handle { ... the dashboard, as today ... }
}
```

The workshop's door rule (`deploy/README.md`, "The door") holds: the
concierge's and the wizard's fixed addresses get 403 on `/host/*`, as on the
workshop's own sites. A factory only under `[concierge]` gets no `/host/`
route: it has no ticket pages.

### 2. The workshop answers a factory site (`crates/workshop/src/web.rs`)

`site()` learns a third kind: `Site::Factory(name)`, when the first label of
`Host` is a factory of `[workshop]` (the ticket pages' set). Only paths under
`/host/` are served on it; anything else is 404. On a factory site:

| Path | What |
| --- | --- |
| `GET /host/bridge.json` | The bridge's answer (below) |
| `GET /host/ticket/<n>` | The ticket page, as on the chat site, with its assets under `/host/` |
| `/host/api/ticket/<n>`, `/host/api/ticket/<n>/<rest>` | The ticket page's JSON, events and presses, the same handlers as `/api/<f>/ticket/<n>/...` on the chat site, with `f` from the site |
| `GET /host/auth/take`, `POST /host/auth/signout` | The hand-off and sign out, below |

The ticket page's script takes its API base from the page, so the same
`ticket.js` serves both sites. Its "Open on GitHub" link stays.

### 3. Sign-in on a factory site (`crates/workshop/src/auth.rs`)

A factory site gets a cookie of its own, as the chat site does, and the same
hand-off fills it: the factory site sends the browser to the landing site's
`/auth/pass` with a state; the landing site, if signed in, sends it back to
`http://<factory>.<suffix>/host/auth/take` with a one-use code; the factory
site trades it for its cookie. `pend` and `pass` take the asking site's
origin instead of assuming the chat site, and accept only the chat site or
a factory site of `[workshop]`.

The factory site's cookies have `Path=/host` (the nonce `Path=/host/auth`),
so the factory's own pages do not send them with their own requests. This
does not isolate the session from a script on the dashboard: the factory
site is one origin, so a script there could press on a ticket page as the
signed-in person. The owner accepted this (2026-11-08): the ticket page on
a factory site is the full page, chat and presses, and the factory's
dashboard is trusted as our own code is. The alternative, a read-only page
with presses on the chat site, was declined. The session is the landing
site's person, the same as on the chat site. Presses from a ticket page on a
factory site check that `Origin` is that factory site, as
`check_chat_origin` does for the chat site.

`bridge.json` and the ticket page's assets need no session. Everything else
under `/host/` does; a page asks for the hand-off, JSON answers 401.

### 4. The bridge's answer

For every visitor:

```json
{"bridge": 1, "host": "industry", "time": "<now>", "ticketLink": "/host/ticket/{n}"}
```

`ticketLink` only for a factory with ticket pages, which on a factory site
is always. The answer is made per request, with `Cache-Control: no-store`.
It is checked against tehas's samples, copied into
`crates/workshop/tests/fixtures/tehas/` with a `SOURCE` naming the tehas
tag or commit, as the `factory-api` fixtures are. Until tehas's build lands
its `api/host-bridge.*.json`, the fixtures are written from the tehas spec
with `SOURCE` naming the spec's merge (722be00c), and replaced by tehas's
own once merged. The check parses the samples and the answer with serde and
compares fields; no JSON Schema dependency. (A call made while writing.)

### 4b. "New ticket" in the menu (2026-11-09)

The owner chose to move the ticket wizard's "New ticket" from a panel to the
bridge, as the first use of injecting into the factory's front end. tehas's
`menu` field (up to 4 `{id, label, url}`, opened in the panels' dock) carries
it:

```json
"menu": [{"id": "ticket", "label": "New ticket", "url": "<[wizard] url>/f/<factory>"}]
```

- The workshop answers it for each factory it serves the wizard for
  (`WizardAccess::serves`), the same set the wizard's routes take.
- The id is the panel's, `ticket`: tehas lets a menu item take the place of
  a panel with its id, so a dashboard that still has the old panel shows one
  item, and the panel comes back if industry goes.
- `industry wizard create` no longer sets the panel; it clears it on every
  factory with `panels`. Why: a panel is written into the factory's `live/`
  and stays after the factory leaves industry, pointing at a wizard that is
  gone; the bridge's item goes with industry.
- Order: tehas's `menu` is released and the factories moved to it before an
  industry with this is installed, or a dashboard loses "New ticket" until
  then.

### 4c. Token use in Performance (2026-11-09)

The owner chose to move the factory's token view from industry's
`/factory/<name>` page into the dashboard's **Performance / Last 10 days**
section. tehas draws it from an optional `tokens` field, proposed in
tehas-app/tehas#1797:

```json
"tokens": {"days": [{"date": "2026-11-09", "requests": 412, "input": 9120000, "output": 81000, "cached": 8700000}],
           "models": [{"model": "example-model", "requests": 3900, "input": 80000000, "output": 700000, "cached": 76000000}],
           "unknown": 0}
```

- Made by `usage::bridge_tokens` from the gate's usage the token page
  draws, narrowed to the factory first (`usage::narrow`), so no other
  factory's rows are in it.
- The last 10 UTC days, ending today. A day or model with no tokens is left
  out. Models are the biggest first, at most 20; a name the dashboard
  refuses (empty, over 80 characters, more than one line) is left out, not
  changed. Counts are held at 10^15.
- `unknown` counts the requests in the window whose usage the gate could not
  read. They are never shown as zero tokens.
- The field is left out when there is no usage read yet, the last read
  failed, or the narrowed answer does not read: no zeros for numbers that
  were not read.
- The token page sits behind the sign-in, so the field does too: with a
  sign-in set up it is given only to a visitor with a session on the
  factory site. Everything else in the answer stays public.
- The Tokens panel and `/factory/<name>` stay until a tehas release draws
  `tokens` and the factories run it (tehas-industry#782, part 2).

### 5. Industry's own links (`crates/workshop`)

`pages::TicketLinks` (from the branch `ticket-links-to-page`) links to
`<factory origin>/host/ticket/<n>`, the factory origin from
`settings::dashboard_origin(<landing>, <factory>)`. Without a sign-in set up,
GitHub, as on that branch. The chat page's queue, pills and waits use the
factory's origin too, from `/api/factories`, which gains each factory's
dashboard origin. Pull requests stay on GitHub.

### 6. Later: notices and ticket notes

Designed now, built as their own tickets once 1 to 5 run. Each follows the
contract's limits.

- **Notices.**
  - Industry alerts (paused, frozen, held by one), to everyone, linking to
    the factory's page on the landing site. They already show as tehas's
    banner from the alerts file; the bridge carries them only if the owner
    wants the alerts file retired, which is a separate decision.
  - Night guard heads-ups (epic #683), to signed-in people only: a line
    such as "A fix for a dependency is being prepared", never the advisory,
    the package or the version, linking to a page under `/host/` that shows
    the detail to people who may read the repository. Never on a public
    answer.
- **Ticket notes.**
  - Blocked by a ticket of another factory, from the GitHub fields the
    ticket state keeps (spec `2026-11-05-ticket-state.md`, blocked-by), text
    such as "waits on tehas-lab #7", linking to that factory's
    `/host/ticket/<n>`.
  - The ticket state's stage where the dashboard does not show it, such as
    "planning" or "in review", from the store.
  - Later, more of the millwright's chat: an "ask" waiting on a person,
    linking to its ticket page.

### Public names

The bridge is on the tailnet names only. A dashboard published under a
public name through a front proxy (tehas-tehas at its public name, for one)
does not get it. No code changes for this: industry's `front` proxy sends
`<project>.<domain>` straight to the factory's docs server on 8080
(`crates/front/src/lib.rs`), and so does any operator's proxy that points at
8080 (spec `2026-10-30-concierge.md`), so `/host/*` there reaches tehas,
which answers 404. Only the tailnet names' Caddy (`names.rs`) routes
`/host/*` to the workshop. `deploy/README.md` says a public proxy must keep
pointing at 8080 and never at the tailnet site. The public page is a standalone factory, GitHub
links, nothing missing. The owner (2026-11-08): not needed, tickets are
always per factory. Off the tailnet the hand-off could not finish anyway,
and serving it would put ticket pages in front of the internet.

## Order of work

1. Route and `Site::Factory`, with `bridge.json` answering `ticketLink`
   (industry host and workshop). Tests: the Caddyfile, `site()`, the
   answer against tehas's samples.
2. Sign-in on a factory site: the hand-off, cookies on `/host`, the origin
   check. Tests as `auth.rs` and `ticket_page.rs` have.
3. The ticket page on a factory site: routes, assets, API base. Tests in
   `ticket_page.rs` for both sites.
4. Industry's own links: the work in the worktree of the branch
   `ticket-links-to-page` (uncommitted: `TicketLinks`, the chat page's
   links, Milestones, the "Open on GitHub" link on the ticket page) is
   folded into this work and moved to the factory origin. It does not ship
   on its own. (A call made while writing.)
5. Release industry. On a host, `sudo industry upgrade` (the owner runs it)
   brings the release; the upgrade runs `workshop create`, which renders
   the names again (`names::apply`), so the route comes with it.
6. Notices and ticket notes, each its own ticket.

Parts 1 to 4 do not need the tehas release: industry's own pages link to the
factory URL as soon as industry ships. The factory dashboard's own links
change once the factory runs a tehas release with the bridge, adopted
through tehas-e2e as AGENTS.md says.

## Constraints

- Industry's rules hold: nothing patches a factory; the bridge is the
  factory's contract, answered from outside it.
- A missing or bad `[workshop]` setting means no `/host/` route and no
  answer, never a guess (fail closed).
- `bridge.json` must answer fast and never fail on GitHub being slow: it
  reads only settings and the store.
- Nothing of this goes into a public repository's text.

## Left to the builder

- How `Site::Factory` is threaded through the router.
- Whether the ticket page's assets are served at `/host/ticket.js` or under
  a folder.
- Test names and fixtures.
