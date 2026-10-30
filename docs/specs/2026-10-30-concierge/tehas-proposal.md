# Proposal for tehas: panels and dashboard keys

**Status**: Filed 2026-10-30 as tehas-app/tehas#1145 (panels) and tehas-app/tehas#1146 (dashboard keys). Written for the tehas repository, as
AGENTS rule 1 of tehas-industry asks: industry never patches a factory, it
proposes there. Two changes, each its own pull request, in either order. Neither
says anything about industry or a concierge, and a factory that uses neither
behaves as today.

## 1. Panels

### Why

A dashboard is a good place to send someone to a page that belongs to the
project: a support chat, a status page, a feedback form, a manual kept elsewhere.
Today that takes a change in tehas, or nothing. A person or a program should be
able to name such a page, and the dashboard should show it, without any of its
code entering the dashboard.

### What

```
tehas panel [--json]
tehas panel set <id> --label TEXT --url URL
tehas panel clear <id>
```

```json
{"api": 1, "panels": [{"id": "support", "label": "Ask us", "url": "https://support.example.org/f/acme"}]}
```

| Field | Rule |
| --- | --- |
| `id` | `[a-z0-9-]`, 1 to 32 characters. `set` on an `id` that exists replaces it |
| `label` | One line, 1 to 24 characters. Control characters become spaces, as in `tehas pause` |
| `url` | `https://` or `http://`, a host, no user or password, at most 512 characters. Its host is not `TEHAS_DOMAIN`, because the frame below is given `allow-same-origin`, which is safe only on another origin. A sibling name such as `support.<domain>` is another origin and is allowed |

- The command is in Rust, in `console/`: this repository keeps a ceiling on its
  bash lines.
- At most 4 panels. A fifth is refused.
- Stored in `state/`, internal. Published atomically to `live/panels.json`, the
  same object. With no panels, the file is removed.
- A URL is public, as all of `live/` is, and the manual says so: it holds no
  secret.
- Setting is safe to repeat. `clear` of an `id` that is not there is fine. Exit 0
  done, 64 a bad argument (nothing written), 78 without an instance. Reading
  makes no network call.
- `tehas api --json` lists the feature `panels`.
- `tehas state pack` needs no change: it takes `state/` and `live/`.

### The dashboard

A new file `host/fun/panels.js` and a few lines of `panels.css`, loaded by both
layouts, `index.html` and `business.html`. No change to `docs.Caddyfile`: it
already serves `/live/`.

- It fetches `/live/panels.json` once at load. A 404 or anything malformed shows
  nothing.
- For each panel, one item in the page's menu, with `textContent`, so a label is
  never HTML. A URL is checked again in the browser with `new URL`: anything but
  `http:` and `https:`, or the page's own origin, is dropped. The URL is set with
  `.href` and `.src`.
- Pressing it opens a dock at the side, full screen below 700 px wide, with a
  close button, Escape to close, focus moved in and back, and a link "Open in a
  new tab" (`rel="noopener noreferrer"`).
- The frame is created on the first press, never at load, so a dashboard makes no
  request to a panel's host until a person asks:

  ```html
  <iframe title="<label>" src="<url>" referrerpolicy="no-referrer" allow=""
    sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox"></iframe>
  ```

- No `allow-top-navigation`. No message channel between the page and the frame.
  No context passed but what is in the URL. Keeping it this small is the point:
  anything that wants more runs its own page.
- The dock is drawn from the theme's tokens, so it follows every theme and the
  dark mode.

A page that refuses to be framed shows the browser's own blank frame, and the
new-tab link still works. That is the page owner's choice.

### Tests

- `test/panel_test.sh`: set, show, replace, clear, repeat; each refused `id`,
  `label` and `url`, the factory's own domain included and a sibling name
  allowed; a fifth panel; `--json` shape; the file gone with no panels.
- A view test of `panels.js`, as `business-view.js` has: the pure function from
  the object to items, with malformed input, an HTML label, a `javascript:`
  URL, and a URL on the page's own origin.
- `test/api_test.sh`: the feature.

### Docs

`host/docs/api.md` (the command), `operating.md` (a person's side),
`features.md`.

## 2. Dashboard keys for the MCP server

### Why

A key today gives every tool: the sessions, their logs and search over them. The
docs are clear about it: "The key is the boundary, not the dashboard." An agent
that only needs what the public dashboard shows must still hold a key that reads
masked logs, and the mask "is a net for accidents, not a wall". A key that can do
less is safer to hand to a program that faces strangers, and is the smallest
thing that fixes this.

### What

```
TEHAS_MCP_DASHBOARD_KEYS="<key> <key>"
```

In `~/.config/tehas/env`, beside `TEHAS_MCP_KEYS`, with the same rules, and refused
in `instance.env` the same way. With `TEHAS_MCP=1`, at least one key in either
list is required. A key in both lists is refused, so no key's scope is a guess.

A dashboard key gets these tools, and no others:

| Tool | Why it qualifies |
| --- | --- |
| `factory_status` | Copies from `live/` only |
| `factory_issues` | Copies from `live/` only |
| `factory_endings` | Copies from `live/` only |
| `factory_stats` | Copies from `live/` only |

Not `factory_console`, though it is under `live/` too: a console is a model's
output, and nothing that wants a summary needs it. Not `factory_issue`, which
also reads the private sessions snapshot.

- `tools/list` with a dashboard key lists these four. `tools/call` of any other
  tool answers exactly as for a tool the server does not have, so the key's scope
  cannot be probed tool by tool. The log line gets `scope=dashboard`, the server's
  own word.
- The server's `Keys` gains the scope. `CALLED` stays the list of what exists.
  A new const `DASHBOARD` lists the four, with a test that every name in it is in
  `CALLED` and that each of its tools reads no directory but `live`.
- `tehas api --json` lists the feature `mcp-dashboard-keys`.
- The server still gets `~/tehas/mcp` and `~/tehas/logs`, for other keys. The
  scope is in the program.

### And one field

`factory_status` gains `hold`, `{why, text}`, copied from `live/dispatch.json`,
left out when nothing holds. `dispatch.json` is public already, and "why is
nothing starting" is the most useful thing to say to someone waiting: "5 cycles
are running (limit 5)". A `text` is cut to 400 characters and masked like the
tool's other free text.

### Tests

In `console/mcp/tests/serve.rs` and `tools.rs`: a dashboard key lists four tools;
each other tool is refused like an unknown one; a full key is unchanged; a key in
both lists stops the server with 78; a dashboard key alone is enough to start;
`hold` present and left out.

### Docs

`host/docs/mcp-server.md`: "What it shows", "Switching it on", the tools table.
