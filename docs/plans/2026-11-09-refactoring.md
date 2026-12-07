# Refactoring: one owner for each job in industry and the factory (2026-11-09)

Read-only review of tehas at b92950d3 (v0.25.6+), tehas-industry at 744196a
(v0.20.0), the seam between them, and front-end tooling options. Nothing was
changed in either repository. File:line references are to those trees.

Amended later on 2026-11-09 after a second read of the plan against the code.
The changes: the ticket fixes are reordered (part 3), the front-end stack is
reduced (part 4), islands are described per repository (part 4a), and the
phases are split and reordered (part 5). Two cautions on the inputs:

- The industry checkout reviewed, 744196a, is 37 commits behind
  `origin/main`, and tags run to v0.20.4. Recheck industry line references
  against main before filing issues from them.
- The tool versions in the part 4 table and the live host timings in part 3 were
  not re-verified in the second read.

Amended a third time on 2026-11-09, on the owner's instruction that no
functionality or mechanism may exist in both tehas and industry, and that
the plan must not leave redundant code behind. Three read-only audits ran
over tehas b92950d3 and industry ecb0b84 (v0.20.4, current main). Their
result is part 6, the overlap inventory. Part 7 answers where contracts
live, after reading tehas-docs. Parts 3, 4 and 5 were changed so that each
either/or is decided and each step names what it deletes. Line numbers in
part 6 come from the audits and are approximate; confirm each before
deleting.

Three earlier recommendations are withdrawn because they would have added a
duplicate: a new `contract` number (`"api": 1` and the features list already
do this), a `tehas-api` crate (industry's `factory-api` crate already holds
the types), and `tehas-ui` as a shared source tree with its own build.

## Issues

Main epic: see the pull request that added this file. Parts: #805 (0, quick
wins), #814 (1, contract), #817 (2, host origin), #831 (3, flow), #837 (4,
front end), #845 (5, helpers). The factory's own refactoring epic is
tehas-app/tehas#1812; it says nothing about industry, and the factory-side
removals of part 6 are not filed there yet.

## 1. Where things stand

| | tehas | tehas-industry |
| --- | --- | --- |
| Rust | 202k lines (106k prod, 95k tests), 10 crates | 195k lines (89k src, 105k tests), 20 crates, 11 binaries |
| Other | 199 counted bash lines (at ceiling) + ~4.5k uncounted (install, bootstrap, scripts, host) | none |
| Tests | 3166 Rust tests, 5112 shell cases in 162 files, 15 .mjs | 4022 tests, 244 s, 4 browser test pages never run |
| Deps | 82 crates in lock, ~9 direct | 178 in lock; hyper + tokio + rustls, no framework |
| Front end | ~8.4k lines in host/fun, Caddy Go templates, plain scripts | ~9k lines across workshop, concierge, wizard; `{{x}}` string replace |

Both are disciplined codebases: unsafe forbidden, clippy clean, `--locked`,
fail-closed settings (tehas), careful auth (industry), pure cores with the
clock and ids injected. Most of the problems are structure and duplication.
The code is not sloppy.

## 2. Findings

### tehas
1. Gate is slow and reads the working tree. status_test.sh alone takes 181 s
   of a 300 s timeout. Today's full gate failed install_fresh_test because
   the untracked `.claude/mind.mv2.lock` leaked into the install fixture.
2. The root `console` crate is a grab bag: 36k production lines (setup,
   update, clean, health, protolab, preview, plan, improve, flags).
3. Crates read the store by spawning `libexec/store` and parsing JSON; 215
   `Command::new` calls in src, dispatch and cycle (including `kill`, `id`).
4. Compatibility weight: two jq-compatible JSON modules (core/src/jq.rs,
   cycle/src/jq.rs), a 2.2k-line state importer, and log lines kept word for
   word as removed bash wrote them.
5. 73 hand-rolled atomic renames; some use fixed temp names
   (dispatch/src/poll.rs:1022), fsync is inconsistent.
6. Everything in `live/` is public. The dashboard reads 12 files, Rust
   writes at least 17, and api.md documents 4.
7. Doc drift: AGENTS.md rule 4 pins mounts of `libexec/work`, which is gone;
   "libexec is all bash" (54 lines); tools.md is 5.2k lines.
8. Hard rule 1 (no product names) is only partly enforced in CI because
   check-generic.names is not committed.

### tehas-industry
1. Inverted layering: engineer depends on the workshop binary crate for its
   GitHub client; workshop and wizard depend on concierge (the optional
   visitor bot) for the model client.
2. Ten HTTPS client setups, three or four GitHub clients, seven `curl`
   shell-outs, three model clients.
3. Two GitHub login implementations. `front` (3.3k lines) is not shipped;
   workshop/src/auth.rs reimplements it.
4. `members = ["crates/*"]` picks up the untracked `crates/.claude/` and
   breaks `cargo test` in this checkout.
5. industry writes typed status structs; workshop reads the same data as
   `serde_json::Value` in 178 places.
6. No shared web layer: three hand-rolled hyper routers (workshop/web.rs
   about 316 arms), three HTML escape functions, `.replace("{{x}}")`
   templating, concierge `include_str!`s workshop's theme.
7. The four `*.test.html` browser tests are never run by the gate or CI.
8. Uneven hardening: workshop unit lacks NoNewPrivileges/ProtectSystem and
   reads plaintext secrets; gateway runs in incus-admin; deny.toml has no
   bans, licences or sources.

### The seam (factory gets features from the industry host)

| Seam | Mechanism | Contract | Tested | Risk |
| --- | --- | --- | --- | --- |
| Factory API | `incus exec … tehas status/limit/drain/history --json` | tehas `api/*.schema.json` | industry against hand-copied samples (SOURCE files) | medium |
| Features | `tehas api --json` features list, plus tag comparisons (create.rs:2212) | api.md | parse tests | medium |
| Host bridge | Caddy routes `/host/*` on the factory name to workshop | tehas schema + spec | tehas: schema; industry: rules re-coded by hand in Rust | medium |
| Alerts | `sh -c` writes `~/tehas/state/industry/alerts.json` (backend.rs:87) | industry-alerts schema | not across repos | medium |
| Settings | files pushed into instance dirs | tehas rules.rs | ~25 names hard-coded in industry, unchecked | medium |
| Labels | string literals (`tehas:ready` 65 times) | host/labels.tsv | nothing | medium |
| Release pairing | per-factory tag + SOURCE notes | plan prose | nothing | high |

1. The "flow in industry" deletions have not happened. pr_title.rs (833
   lines), dispatch/refresh.rs (524), epics.rs (401) and the grant/feed
   settings are still in tehas; industry has its own queue order, epics,
   refresh takeover and PR title rule (queue/src/pull.rs:1-4 says the rule
   "belongs to tehas"). The plan's release pair numbers are stale (it names
   industry v0.9/v0.10; industry is at v0.20).
2. Pairing is not enforced. The plan says `industry settings check` refuses
   a mixed pair; nothing implements it.
3. Contracts are checked only against copies, and they already drift:
   tehas main's bridge sample has `tokens` (#1797), industry's copy does not,
   and industry never produces it.
4. "tehas knows nothing of industry" is not true any more: tehas ships
   industry-alerts.schema.json, reads TEHAS_INDUSTRY_VERSION, has an
   `industry/` state dir. Alerts and bridge `notices` are two channels for
   the same thing.
5. Origin trust is one-way. The workshop session (backed by the person's
   GitHub token) lives on the factory origin under `/host/`, so industry's
   security rests on tehas never serving third-party markup on :8080. That
   promise is written and tested nowhere in tehas. A test cannot prove the
   dashboard has no XSS, so the promise is weak even when written down.
   The cookie is host-only, `Path=/host`, `SameSite=Lax`, with no `__Host-`
   prefix (workshop/src/auth.rs:670); the prefix needs `Path=/`, so it
   cannot be used under `/host`. Previews serve pull-request HTML and script
   at `uat-<n>.` names (tehas host/edge/router.Caddyfile). If those names
   share a registrable domain with the factory site they are same-site and
   can set cookies for the parent domain. To check: the names the live host uses.
   The unshipped `front` crate already uses `__Host-` cookies for this
   reason.
6. One industry binary serves factories at different tehas tags, so the
   contract industry reads is a range of versions, not one. Nothing states
   the range or tests its two ends.

## 3. Ticket view performance

Measured on the live host today:

| Step | Time |
| --- | --- |
| HTML shell, ticket.js (38 KB), theme.css through Caddy | 70-110 ms each, uncompressed, `no-cache` with no ETag, so everything re-downloads each open |
| `tehas status --json` / `history` via incus exec | about 130 ms |
| The issue GraphQL query (last 100 comments with bodies, 100 timeline items) | 0.6-0.9 s, with high variance |
| Factory-site cookie missing | 303 to industry.<host>/auth/pass and back, two more hops |

Why it feels slow:

1. **The view is built twice on every open.** ticket.js calls `GET` for the
   view and also opens `/events`, whose first event is the same full view
   (web.rs:2711). Both miss the cache together. There is no single-flight,
   so a cold open does the GraphQL query twice, plus the floor reads and the
   permission reads twice.
2. **The reads run one after another.** `ticket_view` runs
   `read_issue` (GraphQL), then `progress_of` (floor status and history),
   then `view_for` runs `may_walk_back`, whose `seen()` is an uncached REST
   read of the same issue with the person's token, followed by up to 10
   timeline pages read one after another (wizard_api.rs:295-313). That
   is roughly 0.8 + 0.2 + 0.7 s or more in sequence before anything renders.
3. **The page is blank until all of it is back.** `<main>` holds only a
   noscript line; there is no loading state at all (no skeleton, no
   aria-busy).
4. **Re-sends repeat the whole build.** Every `Change::Queue` for the
   factory re-runs `view_for` for every open stream, including the
   uncached `seen()` GitHub reads (up to 11 calls on the person's token per
   stream per change).

What to do, in order:

1. **Paint from what the workshop already has** (the answer to
   placeholders). The queue sync (`ISSUES_QUERY`, github.rs:75) already
   holds every open issue's title, body, labels, milestone and last 100
   comments. Build a first view from `tab.synced` plus the local store
   (chat, presses, logbook) with no network call and send it at once as
   the first stream event. No inline JSON: phase 4 replaces this first
   event with server-rendered HTML, and an inline path would be a third
   way to deliver the same view. Fields that need GitHub or the floor (closing PRs, label
   history, progress line, Withdraw and Change) arrive with a placeholder
   and fill in from the second event. A closed ticket, which the sync does
   not hold, falls back to a skeleton of the same layout. On a cached open
   the page should paint in about 100 ms. Build the first view with the
   same `ticket_chat::view` as the full one, with the missing fields marked
   unknown. A second builder would let the two views disagree on state.
2. **Derive what `seen()` computes from the App's issue read** and delete
   the REST walk for display. `seen()` and `ticket_chat::state` are two
   derivations of one ticket's state from two reads (part 6, I-3). Then a
   queue change costs no GitHub call per open stream. Only if the GraphQL
   read lacks a field `seen()` needs, cache `seen()` for the same `KEEP`
   as `standing()` instead. Either way the press itself reads again with
   the person's token.
3. **One request and one transport.** Delete the initial `GET` of the
   view; the first `ticket` event renders. ticket.js today has three ways
   to get the view: the `GET`, EventSource (ticket.js:833) and a
   hand-parsed `fetch` stream for the framed page (ticket.js:858-940, with
   a second copy of that parser in wizard.js:904-985). Keep the `fetch`
   stream alone, since it works with and without the session header, and
   move its parser to one shared module. Add a
   single-flight per (factory, issue) around `read_issue`
   (web.rs:1970 is check-then-fetch) so two streams never fire the same
   query.
4. **Run the slow reads concurrently**: `tokio::join!` the GraphQL read,
   the floor reads and `may_walk_back`. The critical path becomes the
   slowest one instead of the sum.
5. **Stale-while-revalidate** instead of the 15 s `ISSUE_FRESH` cliff:
   serve the cached issue at any age and refresh in the background. The
   stream pushes the fresh view when it lands.
6. **Assets**: `encode zstd gzip` in the live host's Caddyfile (one line, also
   helps the factory dashboard), and content-hashed names with
   `immutable` (see part 4). ETags only for the HTML, which keeps its name.
7. **Cookie**: make the factory-site cookie sliding and long-lived so the
   industry.<host> redirect is rare.
8. Later: trim the query (last 20 comments, more on demand), and GitHub
   webhooks so the cache is invalidated precisely instead of by age.

Items 1-4 are each one small workshop pull request. 1 gives most of the
visible gain; 2 removes most of the GitHub calls.

Budget, so phase 0 can be judged done: a cached open paints in 150 ms or
less, a cold open shows content in 300 ms and is complete in about 1 s, and
a queue change costs no GitHub call per open stream. Measure on the live host
before and after.

## 4. Front end: native Web Components with a Rust-only build

Today: plain hand-written scripts, mostly IIFEs; 15 script tags on the tehas
front page; no modules for shared code; theme.css and IBM Plex fonts copied
from tehas into industry by hand ("copied at tehas commit 20829f5e"); no
cache busting anywhere. The good part is that there is no npm build to
remove. Node only runs the `.mjs` logic tests.

Recommended stack (versions checked 2026-11-09 in the first pass). The
amended default is the smaller one: light-DOM elements, JavaScript with
JSDoc types, and a build that only hashes and compresses. The heavier picks
stay in the table as options that need a measured reason.

| Layer | Pick | Why |
| --- | --- | --- |
| Components | Plain custom elements in the light DOM, driven by attributes, styled with `@scope` | No dependency, one theme.css, and the elements work both server-rendered (workshop) and client-rendered from JSON (tehas). Popover, invokers (`commandfor`), View Transitions and anchor positioning are now Baseline and replace dialog, menu and floating libraries. Shadow DOM, declarative shadow DOM and `adoptedStyleSheets` only where an element must be isolated from page styles |
| Language | JavaScript modules with JSDoc types, checked by `tsc --checkJs` | The source is what ships: no strip stage, no source maps. Option: TypeScript with `erasableSyntaxOnly` if JSDoc proves too awkward |
| Type strip | None by default. Option: `oxc` crates 0.158, pinned `=` (weekly 0.x releases); fallback `swc_ts_fast_strip` | Count the crates it adds first. tehas has 82 in its lock; oxc and lightningcss together would likely exceed that |
| Type check | TypeScript 7 native `tsc` 7.0.2 (Go binary, 24 MB, no Node) | Pinned by version in host/versions.env, `tsc --noEmit` in the gate |
| CSS | Plain CSS with native nesting and `@import` flattened by the xtask. Option: `lightningcss` 1.0.0-alpha.72 with `bundler` | An alpha crate with a large dependency tree; add it when minifying or browser targets are measured to matter |
| Bundler | None at first. ES modules + import map + `modulepreload` | 9k lines is about 50 modules; HTTP/2 handles it. Add `rolldown` 1.3 only if the waterfall measures badly; its Rust API is undocumented and moves weekly |
| Reactivity, templating | None. No signals library, no Lit | In workshop the server template is the only renderer (part 4a), so the client has nothing to template. In tehas the elements render from JSON with plain DOM calls and one shared `el()` helper |
| Tests | One runner: a headless browser driven from `cargo test`, for logic and DOM tests alike | Gets the four never-run industry `*.test.html` into the gate. The 15 `.mjs` tests move to it and Node leaves the gate; keeping `node:test` beside a browser runner would be two JS test runners |

Avoid: Stencil (Node compiler), FAST, Rspack and Farm (Node-driven), CSS
module script imports (no Safari; generate `x.css.js` exporting a
`CSSStyleSheet` instead), oxc or rolldown inside `build.rs` (compile time on
every cargo build).

Pipeline, in xtask and not build.rs. The hashing, import map and
compression steps pay for themselves today; they need only a hash crate and
a compressor.

```
web/src/**/*.js   -> tsc --checkJs --noEmit (no transform)
web/src/**/*.css  -> flatten @import
                  -> content hash (8 chars) -> dist/name.HASH.ext
                  -> import map + modulepreload list
                  -> generated assets.rs (path, bytes, mime, etag) for include_bytes!
serve: hashed paths Cache-Control immutable; HTML no-cache; precompressed .br/.gz
```

### Theme, fonts and primitives: one source, in tehas

No shared `tehas-ui` source tree and no shared build crate. tehas keeps
theme.css, the fonts, the favicon and its few primitive elements where they
are. Industry takes them from the pinned tehas release with the same pull
step that brings the schemas and samples (part 7), and deletes its copies:
`workshop/assets/theme.css` (drifted both ways from tehas at 20829f5e), the
four woff2 files, the OFL text, favicon.svg, the block of chat.css copied
from business.css, and the separate palette in wizard.css. The ticket page
and its `tk-*` elements are a flow feature and stay in industry (the
2026-11-04 rule). Each repository has its own `cargo xtask web`; it is
small once it only checks types, hashes and compresses, and a shared crate
for it would link code across the licence line.

### Page model: decided by the no-redundancy rule

An island that the server renders for first paint and the client re-renders
from JSON on each update has two renderers for the same markup. That is the
duplication this plan must not create. So in workshop the server template
is the only renderer: stream events carry rendered HTML for one island, and
the client swaps it in. Custom elements add behaviour only (menus, chat
input, time-ago). This is the Datastar and HTMX model; the swap is about 30
lines, so no library is needed, and one prototype of the ticket page
confirms it before the other pages follow. ticket.js's DOM building
(957 lines) is deleted as the page is ported.

In tehas there is no server, so the client is the only renderer there. One
renderer per page in both repositories.

## 4a. Island architecture

The two repositories get different models, and the shared elements must work
in both:

- workshop has a Rust server and renders full HTML. This is where islands
  apply as described below.
- tehas is Caddy templates over JSON files in `live/`. It stays
  client-rendered: a static shell, with custom elements that read the JSON.
  There is no server render to rely on.

So a tehas primitive element takes its data from attributes or a JSON property and
renders in the light DOM, with or without server-written content inside.

In workshop: the server renders full HTML.
Interactive parts are custom elements that arrive with real content or a
skeleton inside, and a ~1 kB loader upgrades each one by
`load="eager|idle|visible|interaction"` with `import()` of its own hashed
module. First state comes from the HTML or an inline JSON script; updates
come over one SSE stream per page with named events per island, so a queue
change re-sends one island, not the whole view.

Ticket page: title, body, labels and comments are plain HTML from the queue
sync; `<tk-progress>` (live), `<tk-actions>` (waits on the permission read,
skeleton until then), `<tk-chat>` (on interaction), `<tk-logbook>` (on
visible). Slow parts can stream into the same response and be swapped in
from a `<template>`; hyper streams bodies already.

The host bridge is already an island boundary: tehas owns the elements
(`<ticket-chip>`, `<host-menu-item>` in tehas host/fun), industry
owns only the data in bridge.json. Host messages do not use the bridge
(part 6, X-15). That keeps "the answer is data". Do not
let industry ship island code into the dashboard without the two-way origin
rule first.

Exceptions: the factory floor and game view are one island each.

Markdown is rendered in one place per page, never by two renderers that are
meant to agree. Two sanitisers drift, and the ticket page sits on an origin
with a session backed by a GitHub token. Today there is one renderer,
`workshop/assets/markdown.js` (210 lines); tehas uses Caddy's `markdown`
for its docs only. When the ticket page becomes server-rendered, markdown
moves to the server (GitHub's `bodyHTML` for issue text, one Rust renderer
with one sanitiser for chat) and markdown.js is deleted in the same pull
request.

## 5. Plan

Rules for every step, so the plan leaves no redundant code:

1. A step that adds a replacement deletes what it replaces. In one
   repository that is the same pull request. Across the two repositories the
   reader changes first, the writer second, and the old path is deleted
   when the minimum supported tehas version passes it. Each temporary
   double path gets an issue that names the version at which it goes.
2. No step adds a second mechanism for a job that has one. Every either/or
   in this plan is settled in the text or listed under Decisions; none is
   left to the implementer.
3. Each repository keeps a list of retired names (settings, labels, API
   features, modules) and the gate refuses a retired name that comes back.
   tehas already retires settings this way (`TEHAS_FIXER_*`).
4. The plan is done when the three audits of part 6 are run again and
   return only the accepted duplicates listed at the end of part 6.

Releases: `"api": 1` and the features list already version the factory API.
Industry states the lowest tehas version it supports, and the end-to-end repository tests
industry against that version and against the newest (part 7). A tehas
release and an industry release then need not ship as a locked pair. They
can still be planned and announced together, as the 2026-11-04 rule asks.
See decision 3.

Phases 0, 1 and 2 are independent and can run in parallel. Item numbers
(X-, I-, T-) refer to part 6.

### Phase 0: quick wins, gate speed, deletions with no dependency (days)
- Ticket view items 1-4 from part 3 (workshop), measured against the budget
  there. Item 3 deletes the `GET` view path and the EventSource path.
- `encode zstd gzip` in the live host's Caddyfile generator and tehas
  docs.Caddyfile.
- industry: explicit workspace members; deny.toml bans and sources.
- tehas: install fixtures from `git ls-files`; fix AGENTS.md rule 4 and the
  libexec, verify and features.md drift.
- Both: split the slow test files (status_test.sh, industry
  tests/create.rs). Budget: no single test file over 60 s; set a total gate
  time for each repo and record it.
- Deletions that wait on nothing: the `front` crate (I-1), the second jq
  module (T-1), the copied `resolution()` (I-3), the dark-mode CSS nothing
  switches on (I-8).

### Phase 1: one contract, one way to take things from tehas (1-2 weeks)
- tehas `api/` gains a schema and generated samples for every surface
  industry reads and has none for today: panel, history, freeze, limit,
  `tehas api --json`. It also publishes the settings rules, the labels and
  versions.env as files a host can read (part 7).
- One pull step in industry, `cargo xtask tehas pull <tag>`, brings `api/`,
  labels.tsv, versions.env, the release key, theme.css, the fonts and the
  favicon from the pinned tehas release, and CI checks they match that tag.
  It replaces every hand copy (X-20). No other route for tehas files into
  industry is allowed.
- Capability checks use `"api"` and the features list only. Delete the tag
  comparisons (create.rs:2212 and the like). `industry settings check`
  refuses a factory below the supported version.
- `factory-api` is the only crate in industry that parses factory output.
  Workshop and the others read through its types; the `serde_json::Value`
  reads go (I-6).
- Settings shape checks leave industry (X-12). Toolchain version tables
  leave industry (X-13). Release ordering and "newest release" lookup
  leave industry (X-14).
- One channel for host messages (X-15) and one for the dashboard link
  (X-16). In tehas, what a host may use is named for a host, not for
  industry.

### Phase 2: host origin (about a week)
- Move the ticket pages and the workshop session to their own origin,
  `<f>-host.<suffix>`, with a `__Host-` cookie at `Path=/`. Only
  bridge.json stays under `/host/` on the factory origin, served without
  the session.
- Delete what the move replaces: the `/host` cookie and nonce variants and
  the hand-off through `/auth/pass` (workshop/src/auth.rs), and the framed
  page's session-header transport if the frame is no longer needed.
- Check how preview names (`uat-<n>.`) relate to the factory and host names
  on the live host. Refuse POSTs by `Origin` as today.

### Phase 3: flow leaves tehas (one item per release, after phase 1)
Order matters: build or port in industry first, then delete in tehas.
- X-3 PR titles: port `fine_to_merge` to industry, then delete
  pr_title.rs and industry's stand-down branch.
- X-1 grant, feed, retries (pair 2 of the 2026-11-04 plan).
- X-2 WIP and X-4 refresh scheduling (pair 3): industry needs its `wip`
  allowance and a refresh scheduler first.
- X-5 queue order (by `tehas order set`, #1001), X-8 overlap hold, X-9
  epics. X-6 blocked-by stays in tehas.
- X-7 ticket lists in status.json and the three dashboard boards. Removing
  fields from status.json breaks the "added, never removed" rule of
  `"api": 1`, so this item is `"api": 2` or the fields stay and are
  emptied. See decision 5.
- X-10: delete industry's takeover once the supported version has `finish`.
- X-17 disk cleanup. #957 shipped the clean step (`tehasbot clean`). The
  read goes through `tehas disk --cycles` (`cycle-writes`); #1010 deleted
  the Docker read, since every supported tehas lists it. `factory disk`
  reads `tehas disk [--full] --json`, and `disk-probe.sh` is deleted (#828).
  On a low disk the factory's own cycle stop acts (decision 10): industry's
  pause step, which froze the cycle writing most, is deleted, and the guard
  runs the factory's cleaner on the turn it reads a stop at the cap `disk`
  in `tehas history`. Industry's hold stays: it guards the shared pool.
- X-18 and X-19: the workshop keeps spend and achievements (decision 8).
  The dashboard's drawing of bridge `tokens` and its work orders view go in
  tehas first (tehas#1968, v0.30.0); bridge `tokens` and the landing page's
  link to the dashboard's token table went in industry in #829.
- X-11: move what decision 6 names as flow to industry, then delete it in
  tehas.
- Write the standalone baseline into the tehas manual (end of part 6).
- Update the 2026-11-04 plan: it lists less than this phase deletes.
- Set the minimum supported tehas version and delete the compatibility
  code below it.

### Phase 4: front end (1-2 weeks, after phase 0)
- Server templating in workshop (askama or similar). Delete every
  `.replace("{{x}}")` template and the four escape functions as each page
  moves.
- Ticket page: server-rendered islands, stream events carry HTML (part 4).
  Delete ticket.js's DOM building and markdown.js in the same pull request.
- `cargo xtask web` in each repo: type check, content hashes, import map,
  precompression, generated assets.rs.
- Industry's theme and fonts come from the phase 1 pull step; delete the
  copies. Wizard uses theme.css.
- One headless-browser test step in each gate; the `.mjs` tests move to it
  and Node leaves the gate.
- tehas dashboard: the three pages share one module each for the console
  tail, `el()`, time-ago and the label table (T-3).

### Phase 5: one of each inside each repository (ongoing)
- industry: I-2 to I-9. `github-client`, `model-client` and `web-kit`
  library crates; app crates become leaves.
- tehas: T-2 to T-7. Split the console crate (ops, web, front); read the
  store in-process; one `write_atomic`; allowlist `live/`.

## 6. Overlap inventory

From three read-only audits of tehas b92950d3 and industry ecb0b84 on
2026-11-09. Paths under tehas are below `console/` unless they start with
`host/` or `api/`; paths under industry are below `crates/`.

Ownership rule used: tehas owns what one factory needs to turn an issue
into a reviewed pull request, and its own published contract. Industry owns
which work starts, in what order and how much at once, and everything about
people, sign-in and running many factories. The two repositories share no
code (part 7), so each job has one owner and the other side calls it.

### Across the two repositories: flow

| # | Job | Today | Keep | Delete |
| --- | --- | --- | --- | --- |
| X-1 | Who may start work: grant, feed, retries | Both live. tehas `dispatch/src/decide.rs` (`park_holds`, `fixer_ok`, `feed_ok`, `fixer_grant`, `epic_part`, `epic_ready`, about 450 lines), re-checked in `finish.rs` and `questions.rs`. Industry `millwright/src/facts.rs`, `check.rs`, `approvals.rs`, `workshop/src/feed.rs`. Route by the owner's option B (#819, 2026-11-13): tehas v0.30.2 has `tehas start <n>` and feature `host-start` (tehas#1967). Where a factory lists it, industry's batch millwright starts with `tehas start` as the factory's user and holds the retry limit itself; without it, the label under the grant; with `tehas api` unread, nothing starts there. The chat millwright and the feed still label under the grant. The settings crate's refusal of the millwright as a labeller stays | industry | The tehas functions; `TEHAS_MILLWRIGHT_FEED`, `_EPICS`, `_MAX_FEEDS`, `_MAX_RETRIES`, `_MAX_PLAN_ANSWERS`; features `millwright-grant`, `fixer-grant`; label `tehas:millwright-escalated` |
| X-2 | How much at once | Four caps on one thing: tehas slots, `limit` and `TEHAS_MAX_AWAITING` with the open-PR skip (`decide.rs` `room`, `open_pr`, `holds_on_pr`); industry `decision`, `queue/src/pick.rs` lanes, `millwright/src/merge.rs` | tehas slots and `limit` as the one mechanism, industry sets the number | `TEHAS_MAX_AWAITING` and the PR skip in tehas; the `merge.rs` gate in industry |
| X-3 | PR title prefix | tehas `src/pr_title.rs` (833) writes today; industry `queue/src/pull.rs`, `millwright/src/pulls.rs` stand down when the factory has `pr-title` | industry | pr_title.rs, its two call sites, feature `pr-title`, industry's stand-down branch. Port `fine_to_merge` first |
| X-4 | Refresh scheduling and conflict takeover | tehas `dispatch/src/refresh.rs` (524), `decide/retry.rs`, the refresh lane, `tehas-refresh.timer`; industry `millwright/src/stale.rs` and `control/src/refresh.rs`, which asks with `tehasbot refresh --pr N` (#821). It asks for a bot pull request from any branch, as the scan did, and skips an issue that runs, is escalated or is planned, which the factory's start check drops too. It asks for none whose paths meet an issue that runs or that the start order lets start, and the workshop keeps an issue out of the order while an asked or running refresh meets it, the refreshed pull request's changed files counted as its issue's paths; the queue's page says why an issue is held, `industry status` why a refresh is (owner, 2026-11-13, #824). `takeover.rs` is already gone (X-10) | industry schedules, tehas runs a refresh when told: `--pr`, features `refresh-pr` and `refresh-pr-starts` (`refresh-pr-lane` later), the dispatcher's start checks, the lane (`TEHAS_REFRESH_SLOTS`), `TEHAS_REFRESH_MAX`, label `tehas:refreshing` | The tehas scheduler, timer and service; `tehasbot refresh` without `--pr`; `TEHAS_REFRESH_CONFLICTS`, `_EVERY`; feature `refresh-conflicts`; the setting's reason in `refreshHold` |
| X-5 | Queue order | tehas `order_by_labels`, `order_by_field`, `candidates`; industry `queue/src/pick.rs`, `order.rs`, writes `tehas:next` | industry ranks; the order goes to the factory by `tehas order set --only`, which the factory keeps on disk until it is replaced or cleared (tehas#1918, v0.29.0; #1001) | In tehas `tehas:urgent`, `tehas:next`, `TEHAS_PRIORITY_FIELD` ordering and `TEHAS_LOW_GATE`. In industry the `tehas:next` writes, once the minimum supported tehas has `start-order` |
| X-6 | Blocked-by parsing | Two parsers of the same marker: tehas `decide.rs` (`blockers`, `named_blockers`, `blocked_ok`, `links_ok`, `label_alone`); industry `workshop/src/github.rs` 203-316, `queue/src/fields.rs` | tehas holds on blockers; industry mirrors the hold, the marker and the links, for its view and fields (owner, 2026-11-12, #1001) | Nothing in tehas: a factory run on its own must still hold an issue until its blockers close |
| X-7 | Ticket state from labels, ticket lists | tehas `src/queue.rs` (1543) writes lists to status.json, drawn as boards on three pages (`dashboard-view.js`, `business-view.js`, `game-view.js`); industry derives and draws the same in workshop | industry | The tehas lists and the three board sections with their filter and search code. tehas keeps stage counts, running cycles and the console |
| X-8 | Overlap hold | Two grammars: tehas `core/src/overlap.rs`, `overlap_ok`, `TEHAS_OVERLAP_HOLD`; industry `millwright/src/overlap.rs` | industry, one grammar (`queue::paths`) for the queue's hold, the refresh hold and `industry-millwright overlap`. Held issues are left out of `tehas order set --only` (#1007), an issue in review counts as busy while a cycle or a refresh works on it (#1037), and refreshes and starts hold each other both ways (owner, 2026-11-13, #824). Done when a hosted factory runs a release with `start-order` and tehas#1951 | The tehas module, check and setting |
| X-9 | Epics | tehas `epic_ok`, `decide/epic.rs`, `src/epics.rs` (401), `host/fun/epics-view.js` (140) and two page sections; industry `workshop/src/github.rs`, `queue/src/order.rs`, milestones | industry | All of the tehas side. Check first what `tehasbot health` takes from epics.rs |
| X-10 | Stopped-cycle recovery | tehas `dispatch/src/finish.rs`, `auto_finish.rs`; industry `millwright/src/takeover.rs` (1326), written for factories without `finish` | tehas | takeover.rs, once the supported version has `finish` |
| X-11 | Planning sessions, improvement loop, review loop, `TEHAS_OWNER` | tehas only (`src/plan*`, `decide/plan.rs`, `src/improve/`, `src/review.rs`); industry has skills and the wizard | decision 6: planning sessions and review stay in tehas; the improvement loop moves to industry | The tehas improvement loop, once industry has it |

### Across the two repositories: operations

| # | Job | Today | Keep | Delete |
| --- | --- | --- | --- | --- |
| X-12 | Settings shape checks | tehas `core/src/settings/rules.rs` (about 110 names); industry `settings/src/lib.rs` re-codes repo, domain, login, app triple, labellers, key shapes, with about 25 names hard-coded. The two `is_domain` already differ | tehas | Industry's shape checks. It keeps only its own constraints. `factory create` asks the release's console (`settings-rules`, tehas v0.29.0, #809) before it pushes `instance.env`, and refuses a release without it. `industry settings check`, `factory create` and `factory upgrade` read the required settings from the pulled `api/settings-rules.json` before anything is touched; the shape copies are gone (#1034) |
| X-13 | Toolchain versions | tehas `host/versions.env`; industry `industry/src/workshop.rs` 115-230 and 729-965 has its own table, already behind (node 22.22.1 against 22.23.4, pi 1.3.0 against 1.5.0) | tehas | Industry's table and checksum lists |
| X-14 | Release ordering, newest release | tehas `src/update/release.rs`, `src/platform.rs`; industry `lifecycle.rs` `newest_release`, `newer`, `tick.rs` `off_tag`, and a hand-copied release key (create.rs:909) | tehas verifies and orders, industry decides when | Industry's `newer` and `newest_release` (read `versions.platform.latest`). The key comes through the pull step. tehas stops saying "run tehas update" when a host runs updates |
| X-15 | Host messages on the dashboard | Two channels. Alerts file: industry writes `state/industry/alerts.json`, tehas health reads it, versions.js draws it. Bridge `notices`: tehas draws them, industry never sends any | One host-message verb in tehas (name to choose; `notice` is already the preview notice module). It works with the workshop down and reaches health and MCP, which the bridge cannot | The alerts file writer and reader, `industry-alerts.schema.json`, the versions.js banner, bridge `notices` and its drawing code, the `TEHAS_INDUSTRY_VERSION` switch. tehas v0.29.0 has `tehas host-message` (`host-message`, `host-message-health`); industry sends its alerts that way to a factory that lists both (#812), and no notices on the bridge. With `LOWEST` at v0.29.0 the alerts file writer is gone (#1036); `TEHAS_INDUSTRY_VERSION` stays, since tehas v0.29.0 health still reads it for `checks.industry` and the footers |
| X-16 | Dashboard link to the ticket page | `tehas panel set` from industry and bridge `menu`, both live with the same id | decision 7: the bridge `menu` for the team's links ("New ticket", "Releases"), a hand-set panel for the concierge | Industry's `tehas panel set` and `clear`: the wizard runs neither, and `concierge create` sets no panel and prints the line a person runs instead (#813). A panel already set stays; industry never clears it. factory-api's `Panel`, `Panels`, `PanelSet`, `panel_clear`, `PANELS_MAX` and the `panels` feature word are gone |
| X-17 | Disk cleanup inside a factory | tehas `src/clean.rs`, the clean timer, the cycle's disk stop; industry `industry/src/disk.rs` prunes build cache and images by direct docker calls (1077-1140) | tehas cleans, industry decides when and guards the pool | Industry's prune and image rule: gone in #957, which runs `tehasbot clean`. The read of what each cycle writes uses `tehas disk --cycles` (tehas v0.28.0, `cycle-writes`); the Docker read went in #1010. `industry factory disk` and the millwright read `tehas disk [--full] --json` (feature `disk`) since #828; the probe is gone. Industry's freeze on low disk (the pause step): gone in #828, decision 10; the guard cleans a factory after it stops a cycle at the cap `disk`. Industry's hold of the pool stays |
| X-18 | Token spend shown to people | Workshop usage page, and the same table drawn on the dashboard through bridge `tokens` (tehas #1797) | industry, workshop (decision 8) | tehas: the dashboard's drawing of bridge `tokens` and the `host-bridge-tokens` feature; industry: bridge `tokens`, after the factory stops reading it (gone in #829) |
| X-19 | Work orders and achievements | tehas `host/fun/work-orders.js`, `analytics/src/orders.rs`; industry `workshop/src/achievements.rs`, `achievements_panel.rs` | industry, workshop (decision 8) | tehas: the work orders view and `analytics/src/orders.rs` |
| X-20 | Hand copies | Status, bridge, panel, history and freeze samples; theme.css, fonts, favicon, part of chat.css; `STAGES` in `concierge/tests/reach.rs`; edge-router names; image name constants. The bridge sample copy is already stale | tehas | Every copy; the phase 1 pull step replaces them |

Confirmed as layered, not duplicated: drain, limit and freeze (industry
calls the tehas verbs), state move, the edge (one generator per hop),
systemd units, the MCP proxy.

### Inside industry

| # | Duplicate | Survivor |
| --- | --- | --- |
| I-1 | Two logins: `front` (about 1,900 lines, not shipped, one test constant used) and `workshop/src/auth.rs` | workshop. Delete the crate |
| I-2 | GitHub access: `workshop/src/github.rs`, `concierge/src/github.rs`, `millwright/src/github.rs`, `industry/src/github_app.rs`, seven `gh` shell-outs; the installation token minted in three places | One `github-client` crate from workshop's; the mint in `github-app` |
| I-3 | Ticket state and label lists in about ten places (`queue/src/ticket.rs`, `workshop/src/github.rs`, `wizard_api.rs`, five millwright files, `mcp/src/records.rs`, chat.js, ticket.js); `seen()` against `ticket_chat::state`; `resolution()` copied verbatim | `queue/src/ticket.rs`, fed by labels.tsv from the pull step |
| I-4 | Three model clients | `concierge/src/model.rs`, moved to `model-client` |
| I-5 | HTTPS connector block ten times; six hand-rolled routers; reply helpers three times; `bearer` four; `secret()` three; HTML escape four; hex four; constant-time compare three; `now()` eight; two random-id sources | One `web-kit` crate and one util module |
| I-6 | Typed in `industry`, read as `Value` in workshop (usage, status, alerts, history) | The typed structs, in `factory-api` or one wire crate |
| I-7 | Atomic write in about 16 files | One function |
| I-8 | JS: `el()` six times, the fetch-stream parser twice, the `#N` linkifier twice, time-ago three times; dark-mode CSS nothing switches on | One module each; delete the dead CSS |
| I-9 | Tests: `testing::TestDir` beside about 33 private copies; four fake servers; `fleet/tests/common` is a declared copy of industry's; `free_port` three times | `crates/testing` |

### Inside tehas

| # | Duplicate | Survivor |
| --- | --- | --- |
| T-1 | `core/src/jq.rs` (549) and `cycle/src/jq.rs` (417) | core; port `compact`, `remove`, `each_string` |
| T-2 | Atomic write in at least 11 files | One `write_atomic` in core |
| T-3 | The three dashboard pages repeat the console tail, `el()` (five times), the label table (three) and time-ago (three) | One module each in host/fun |
| T-4 | `now()` seven times and `iso` five outside `core/src/time.rs` | core |
| T-5 | The root `console` crate, 36k lines of unrelated verbs | Split into ops, web, front |
| T-6 | Store read by spawning `libexec/store` | In-process read |
| T-7 | The 2.2k-line state importer and log lines kept as bash wrote them | Deleted below the minimum version |

### What a standalone factory keeps

Standalone tehas is supported and tested (install, update and release
tests; health without a host). It does less than a factory run by industry
but must still work. After phase 3 it has: ready, blocked (it holds an
issue until its blockers close), plan and planning sessions, the
lowest-numbered ready issue first, its slots, `limit`, pause, drain,
finish, and its own cleanup and update. It no longer has feed, the awaiting
cap, refresh scheduling, ranking, title prefixes, the overlap hold, epics or
the ticket boards: those are industry's, and a factory run by industry gets
its ranking by `tehas order set`. See decision 4.

### Accepted duplicates

With no shared code across the licence line, these exist once on each side
and stay: GitHub App token signing, the test helper for writing an
executable, time-ago formatting, per-run token counts in tehas beside
per-request records in the gateway (different facts), and model failover
in tehas for standalone use (industry strips it from hosted factories).

Blocked-by holds, the marker and native links: tehas `decide.rs` holds;
industry's `queue::blocked` mirrors it for the ranking, the start order, the
ticket page and its history, the fields and the millwright's epic chain. Kept because a factory run on its own must still
hold (owner, 2026-11-12, #1001).

## 7. Where contracts live

Read for this: tehas-docs `wiki/overview/interfaces.md`,
`wiki/decisions/licensing.md`, `wiki/decisions/end-to-end-tests.md`.

Contracts stay in tehas, not in tehas-docs:

- tehas is public and Apache-2.0; tehas-docs is private and proprietary. A
  public factory cannot keep its contract, or the tests that check it,
  where its users and its CI cannot read.
- The rule in force is "the producer publishes the contract, the consumer
  pins it", and tehas generates the samples from its own code. Schemas kept
  away from that code are a second copy, which the tehas-docs schema names
  as the failure to avoid.
- The bridge and host messages are sent by industry but defined by tehas:
  it is the factory that says what a host may hand it (owner, 2026-11-08).
  Any host implements it.
- A third public contracts repository would add a release to coordinate
  and separate the schemas from the code that generates them.

What neutral ground holds:

- the end-to-end repository holds the manifest of versions that work together and runs the
  released parts against each other. The supported range (lowest version
  and newest) is tested there. No second compatibility table.
- tehas-docs holds the register: one row per seam with its owner, where
  the contract is, its version field and where the consumer checks it. The
  table in interfaces.md is that register. It lacks rows for setting names,
  labels, versions.env, the environment variables a host may set, and the
  host-message verb.

The contract set after phase 1, all in tehas:

| Contract | Where | Versioned by | Industry takes it by |
| --- | --- | --- | --- |
| Factory API output (status, history, limit, freeze, panel, api) | `api/*.schema.json` with generated samples | `"api"` and the features list | pull step, parsed in `factory-api` |
| Host bridge | `api/host-bridge.schema.json` | `"bridge"` | pull step, workshop's output checked against the schema |
| Host messages | the host-message verb | `"api"` | calls the verb |
| Settings names and rules | published rules file, or the checker run on the host | tehas release | pull step or the checker |
| Labels | `host/labels.tsv` | tehas release | pull step, one labels module |
| Toolchain versions, release key | `host/versions.env`, `host/release/minisign.pub` | tehas release | pull step |
| Theme, fonts, favicon | `host/fun` | tehas release | pull step |
| Analytics export | export schema | `"schema"` | as today |

Labels need a split by owner as flow moves: labels only industry writes
and reads (after X-1 to X-9) leave labels.tsv and are defined in industry.

## Decisions for the owner
1. Ticket pages on a separate host origin. Recommended: the cookie cannot
   be hardened under `/host`, and the alternative rests on tehas's
   dashboard never having an XSS.
2. Minimum supported tehas version. It decides when compatibility code and
   X-10 can be deleted. Decided 2026-11-12: v0.25.1, the first release
   where the factory finishes a stopped cycle itself (#953).
3. Releases: a supported version range tested in the end-to-end repository (recommended),
   or locked pairs. This changes how the 2026-11-04 "synchronised
   releases" rule is carried out.
4. Standalone tehas loses the flow features listed in part 6. Recommended
   under the 2026-11-04 rule; confirm, since tehas is public. Confirmed
   2026-11-12, and narrowed by the owner the same day: a factory run on its
   own does less but must still work. Ranking, epics, refresh scheduling and
   the overlap hold are industry's. Ready, blocked, plan and planning keep
   working without industry.
5. X-7 removes fields from status.json. Either `"api": 2`, or the fields
   stay in the schema and are emitted empty until a later version 2.
   Recommended: `"api": 2`, planned once, with the other removals of
   phase 3 in the same version.
6. Are planning sessions (`tehas:plan`, `tehas:refine`), the improvement
   loop, the review loop and `TEHAS_OWNER` flow or production? They exist
   only in tehas. Recommended: review stays in tehas as production;
   planning and improvement, which file and rewrite issues, move to
   industry. Decided 2026-11-12 as recommended (#961), then amended by the
   owner the same day (#1001): planning sessions stay in tehas. The
   improvement loop still moves.
7. Dashboard link (X-16): `tehas panel` or bridge `menu`. Recommended
   rule: a host reaches a factory by a verb when the factory must keep the
   state with the host down, and by the bridge for per-person data in the
   browser. By that rule the link is bridge `menu`, and industry stops
   calling `tehas panel set`. Check what the wizard dock needs from panels
   first. Decided 2026-11-13 as recommended, option A (#813): the wizard
   needs nothing from panels, the bridge menu carries the team's links, and
   the concierge's panel is a person's step. `concierge create` prints the
   one `tehas panel set concierge` line for each factory and runs none, and
   a panel set before stays.
8. Spend and achievements (X-18, X-19): shown in workshop or on the
   factory dashboard, not both. Recommended: workshop, since they are per
   person and per ticket. This removes bridge `tokens`, added two days ago
   in tehas #1797. Decided 2026-11-13 as recommended: both stay in the
   workshop, and the dashboard's copies go.
9. Types in front-end code: JSDoc with `tsc --checkJs` (recommended, no
   strip stage), or TypeScript stripped by oxc.
10. Low disk (X-17): which stop acts in the hosted case, the factory's
   cycle stop or industry's freeze of the cycle that writes most. Decided
   2026-11-13: the factory's own stop acts, and industry makes sure the
   factory is cleaned up after it. #828 deletes the freeze (the pause step
   and its `[disk] pause_*` keys, which still load and are said as no
   longer used) and runs `tehasbot clean` on the guard turn that reads a
   stop at the cap `disk`, not only when the prune step is on. Industry's
   hold stays: it reads the Incus pool every factory and other tenant
   shares and holds every factory at once, which no single factory's
   lines can see.
