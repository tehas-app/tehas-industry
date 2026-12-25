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
  tickets: ticket notes. Notices are not sent on the bridge (#812).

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
| `GET /host/ticket/<n>` | A 303 to the host site's `/ticket/<n>` (section 5b) |
| `/host/cli/...` | A terminal's sign-in and chat, with a bearer token (spec `2026-11-11-terminal-chat.md`). Withdrawn: removed in #1671, now 404 |

No route there reads or sets a cookie (#816). The ticket page's script takes
its API base from the page, so the same `ticket.js` serves the chat site and
the host site. Its "Open on GitHub" link stays.

### 3. Sign-in on a factory site (retired)

Retired by tehas-industry#816: a factory site holds no session, and the
routes below are gone. The ticket page and its session are on the host site
(section 5b). Kept as the record of what was built first.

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
It is checked against tehas's samples, `api/host-bridge.*.json` in
`vendor/tehas/`, which `cargo xtask tehas pull <tag>` takes from the
pinned tehas release. The check parses the samples and the answer with serde and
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

### 4c. Token use in Performance (2026-11-09, removed 2026-11-13)

Industry once sent the factory's token use in an optional `tokens` field
(tehas-app/tehas#1797), and the dashboard drew it in **Performance / Last
10 days**. Owner decision 8 (2026-11-13, refactoring plan X-18) shows token
spend and achievements in the workshop only. tehas v0.30.0 stopped drawing
`tokens` (tehas#1968) and accepts and ignores an answer that still carries
it; industry stopped sending it in #829, for every factory version. A
factory on an older tehas no longer draws the table, as decided.

- The landing page links "tokens" to `/factory/<name>` for every factory,
  never to the dashboard's `#period`.
- `/factory/<name>` holds the factory's token history, its achievements
  and the link to its milestones.

### 5. Industry's own links (`crates/workshop`)

`pages::TicketLinks` (from the branch `ticket-links-to-page`) links to
`<factory origin>/host/ticket/<n>`, the factory origin from
`settings::dashboard_origin(<landing>, <factory>)`. Without a sign-in set up,
GitHub, as on that branch. The chat page's queue, pills and waits use the
factory's origin too, from `/api/factories`, which gains each factory's
dashboard origin. Pull requests stay on GitHub.

Since #2098 these links go straight to the ticket's page in the shell,
`<landing origin>/f/<factory>/t/<n>` (spec `2026-12-01-ui-layer.md`);
`/host/ticket/<n>` stays for the dashboard's `ticketLink` and redirects
there.

### 5b. The host site (2026-11-11, tehas-industry#815)

Section 3 left the session on the factory's origin, so industry's security
rested on tehas never serving another party's markup there. A test cannot
show a dashboard has no XSS, and the cookie could not be hardened under
`/host`: the `__Host-` prefix needs `Path=/`. The refactoring plan (part 2,
seam finding 5; owner decision 1) moves the ticket pages and their session to
a site of their own.

**The name.** Each factory's host site is `<factory>-host.<suffix>`, the
suffix as `[workshop] url` names it, for every factory of `[workshop]` once
`url` is set. `-host` and the factory's name are one DNS label, so the host
site is a sibling of the factory's site and never a name under it. Up to
0.37.x the label was a setting, `[workshop] host_label`, because no name had
been chosen; the owner fixed it to `-host` for 1.0 (#1401). 1.0 takes the old
key only as `"-host"`, with a note to take it out, so one settings tree
serves 0.37.x (which needs it) and 1.0 during the upgrade; any other value is
refused with 78. The settings refuse:

- a host site that is a factory's name, or longer than a DNS label;
- `http` under a suffix of more than one label (below).

**How preview names relate to factory and host names.** On the running host
the names are under a suffix of one label (the example `tehas`), over plain
HTTP. Caddy sends `<project>.<suffix>` to the dashboard and any name under it
to the factory's edge router (`names.rs`), which serves pull-request previews
at `uat-<n>.<project>.<suffix>` and Protolab pages at
`lab-<n>.<project>.<suffix>` (tehas `host/edge/router.Caddyfile`). The
Protolab pages are removed in industry 2.0: tehas 2.0 has no Protolab
(tehas#2826). So:

- A preview is a name under its factory's site. A browser takes an unknown
  one-label suffix as a public one, so the registrable domain is
  `<project>.<suffix>`: a preview is same-site with its factory's dashboard,
  and its script can set a cookie for `<project>.<suffix>` that the
  dashboard is sent.
- The host site `<project>-host.<suffix>` is a registrable domain of its
  own. Neither the dashboard nor a preview can set a cookie it is sent: the
  only shared parent is the suffix, which a browser refuses as a cookie's
  `Domain`. Checked in headless Chromium 156 while writing (preview
  `uat-1.acme.tehas` setting cookies with `Domain=tehas` and
  `Domain=acme.tehas` from a header and from script): `acme.tehas` received
  the `acme.tehas` ones, `acme-host.tehas` received none.
- Under a suffix of two labels over http (`tehas.lan` in the same check),
  the preview's `Domain=tehas.lan` cookies reached the host site. Hence the
  settings refuse `http` there. Over https the session cookie has the
  `__Host-` prefix, which a browser takes only from the host site's own
  origin, so any suffix is safe.

**The routes.** With the label, the workshop serves on each host site, at its
root:

| Path | What |
| --- | --- |
| `GET /ticket/<n>` | The ticket page, its files at the root as on the chat site |
| `/api/ticket/<n>`, `/api/ticket/<n>/<rest>` | Its JSON, events and presses |
| `GET /auth/take`, `POST /auth/signout` | The hand-off and sign-out |
| The page's files and fonts | Without a session |

Anything else is 404. A press, and sign-out, must come with `Origin` of the
host site itself, as before; the factory's site, a preview and the chat site
are refused. No answer carries an `Access-Control-*` header, so a script
elsewhere cannot read one, and the page cannot be framed. Sign-out goes to
the factory's own front page.

**The cookie.** The host site's session is at `Path=/`, host-only,
`HttpOnly`, `SameSite=Lax`. Over https it is `__Host-industry_session`
(`Secure`), and the nonce `__Host-industry_signin`; the host site reads the
prefixed name alone, so a cookie without the prefix that another name set is
nothing there. The landing and the chat site go by the same names. Over
http a browser refuses the prefix, so the names stay
`industry_session` and `industry_signin`, which only a suffix of one label
keeps apart. The landing site's hand-off fills it: the host site sends the
browser to the landing site's `/auth/pass` with a state, and the landing
site sends it back to the host site's `/auth/take` with a one-use code.

**The factory site.** The factory site's `/host/` keeps:

- `GET /host/bridge.json`, served without a session. Nothing in it is
  private: it carries no token use (4c).
- `GET /host/ticket/<n>`, a 303 to the host site's `/ticket/<n>` with no
  session read. tehas's contract takes a `ticketLink` under `/host/` alone,
  so the dashboard's link goes through here; industry's own pages link the
  same way for now.

Everything else under `/host/` is 404 there, and no cookie is set or read.

**Caddy.** `names.rs` writes a site for each host site that goes to the
workshop whole, behind the same door as the factory site's `/host/*`. No DNS
change: the bridge's dnsmasq answers every name under the suffix. Setting the
label: `industry workshop create` writes the names again and restarts the
workshop, which reads the label when it starts.

**Done in #816.** The `/host` cookie and nonce variants, the hand-off to
`/host/auth/take`, the ticket page, its API and files under `/host/`, and
the terminal's approve page there are deleted. Nothing refuses their names
yet: the list of retired names comes with #1011, and #816 stays open until
these go in it, with ref #816: `host_cookie`, `clear_host_cookie`,
`host_nonce_cookie`, `clear_host_nonce`, `HOST_PATH`, `HOST_AUTH_PATH`,
`/host/auth/`, `/host/api/`, `/host/cli/approve`, `Path=/host`,
`TicketHome::Factory` and `host_asset`. Industry's own links still go
through `/host/ticket/<n>` and its 303; pointing them straight at the host
site is left for later.

### 6. Later: ticket notes, and no notices

Designed now, built as their own tickets once 1 to 5 run. Each follows the
contract's limits.

- **Notices: not on the bridge (#812).** A host message to a factory goes
  by one verb, `tehas host-message` (tehas v0.29.0), which works with the
  workshop down and reaches the factory's health and MCP server, which the
  bridge cannot. Industry's alerts (paused, frozen, held by one, liveness)
  go that way.
  Industry sends no `notices` in `bridge.json`. The night guard's heads-ups
  (epic #683), meant for signed-in people only, need a design of their own,
  since a host message is public.
- **Ticket notes.**
  - Blocked by a ticket of another factory, from the GitHub fields the
    ticket state keeps (spec `2026-11-05-ticket-state.md`, blocked-by), text
    such as "waits on tehas-lab #7", linking to that factory's
    `/host/ticket/<n>`.
  - The ticket state's stage where the dashboard does not show it, such as
    "planning" or "in review", from the store.
  - Later, more of the millwright's chat: an "ask" waiting on a person,
    linking to its ticket page.

### 7. Obeya's part (tehas-obeya's spec `2026-11-18-obeya.md`)

Where Obeya runs and is on for a factory (`[obeya]`, `[workshop] obeya`),
its menu item and ticket notes join the answer.

- **A poll, never on the request path.** The workshop asks
  `GET /bridge/<factory>.json` with `X-Industry-Obeya` at
  start and every 30 seconds, with a 2 second limit and at most 64 KiB
  read, and keeps each factory's last good fragment
  (`workshop::fragment::read`). A fragment counts when it is JSON, of
  `"fragment": 1`, names the factory asked about, and has a `time` within
  120 seconds of the workshop's clock. A 404 forgets the factory's
  fragment; any other failure keeps the last good one until it is old.
- **Asked on the host, never over the public site.** The workshop asks
  Obeya at its fixed address on the bridge (the third of the fixed
  addresses, below the wizard's) and `[obeya] listen`'s port, over plain
  HTTP, with `Host` set to `[obeya] url`'s authority, the name Obeya's
  site is served under. The request stays on the host, so Obeya's key is
  never sent over a network, whatever `[obeya] url`'s scheme. A workshop
  with `[obeya]` that cannot tell that address (no `[gateway]`, or one not
  on IPv4) does not start; one told no address asks nothing.
- **A pure merge, fail closed** (`workshop::fragment::merge`, after
  `bridge_answer`). No fragment, or one kept more than 120 seconds ago:
  the answer as it was. Otherwise one menu item of id `obeya`, labelled
  `Obeya`, with the address `<[obeya] url>/f/<factory>/` exactly, goes
  after industry's items while there are fewer than four, and never takes
  another item's place. Its `open` is passed on only when it is a value
  the vendored tehas contract's `menu[].open` takes
  (`vendor/tehas/api/host-bridge.schema.json`, read by
  `workshop::fragment::opens`). The vendored tehas has no such field yet,
  so today it is dropped; pulling a tehas that has it passes it on with
  no code change, and a test says when that happens. Ticket notes go after industry's own: issue 1 to
  999999999, at most three a ticket and 200 in all, and only the texts the
  Obeya spec names for a ticket's state ("A question waits for an
  answer", "Stopped, waiting for a person"). The bridge is public, so no
  free text, other label or deeper address is passed on: a new note needs
  a change here too. An element that breaks a rule is dropped alone.
- **Note links.** A link Obeya gives is not read. Each note links
  `/host/obeya/ticket/<n>`, which the factory site answers with a 303 to
  `<landing origin>/f/<factory>/t/<n>`, the ticket's page in the shell,
  and 404 where Obeya is not on. tehas takes a note link only as a path
  under `/host/` or an `https://` address, and the landing site may be on
  `http://`.
- **The landing page** links Obeya's room for each factory Obeya is on for,
  beside its dashboard, at `/v/obeya/room?factory=<factory>` in the shell,
  while industry has a copy of the room's view that it vouched for.
- The notes come from ticket state alone, never from a person's chat:
  the bridge is public.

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
   check. Built, then retired by #816 for the host site (section 5b).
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
through the end-to-end repository as AGENTS.md says.

## Constraints

- Industry's rules hold: nothing patches a factory; the bridge is the
  factory's contract, answered from outside it.
- A missing or bad `[workshop]` setting means no `/host/` route and no
  answer, never a guess (fail closed).
- `/host/` on a factory's origin is the host's namespace by tehas's frozen
  contract, from v1.0.0-beta.2 (tehas `host/docs/contract.md`). Industry
  puts only host-side things there: `bridge.json`, the ticket page and Obeya's
  ticket notes (a terminal's routes too, until #1671). Nothing under it serves a
  factory's own content (#1400).
- `bridge.json` must answer fast and never fail on GitHub being slow: it
  reads only settings and the store.
- Nothing of this goes into a public repository's text.

## Left to the builder

- How `Site::Factory` is threaded through the router.
- Whether the ticket page's assets are served at `/host/ticket.js` or under
  a folder.
- Test names and fixtures.

## With Obeya on

This applies where Obeya runs and is on for a factory, as tehas-obeya's
spec `docs/specs/2026-11-18-obeya.md` describes it. Its part of the bridge
is in section 7, "Obeya's part".

- The workshop's poll of Obeya's fragment, which carries industry's key
  for Obeya (`X-Industry-Obeya`), goes to Obeya's fixed address on the
  host's bridge with `Host` set to `[obeya] url`'s authority, never through
  the public site. The key stays on the host whatever `[obeya] url`'s
  scheme. The menu item and the note links still name `[obeya] url`.
