# One GitHub App per industry

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

Design, 2026-11-10. Owner decisions from the conversation of that day are
marked **(owner)**; calls made while writing are marked **(call)**.

## Why

An industry and its factories act on GitHub through too many identities. Code
on main knows five GitHub Apps, an OAuth app, three kinds of user token and a
deploy key. A deployment shows several bots on the same issues
(`tehas-app-bot[bot]`, `tehas-app-millwright[bot]`, `to-industry[bot]`,
`to-millwright[bot]`), and each app is made by hand from a manual page.

The owner wants one identity, made by a wizard during installation:

- one GitHub App per industry, installed on all its factory repositories,
  acting for every function **(owner)**;
- a factory without an industry: one app of its own, the same way **(owner)**;
- the wizard runs in the host's shell; the owner logs in on GitHub in a browser
  once, which doubles as a check **(owner)**.

## Today (origin/main, 2026-11-10)

tehas (the factory):

- A GitHub App (`TEHAS_GITHUB_APP_ID`, `TEHAS_GITHUB_APP_INSTALLATION`,
  `TEHAS_BOT_LOGIN`, key `~/.config/tehas/github-app.pem`), or the user-token
  fallback (`GH_TOKEN`, `GH_CYCLE_TOKEN`, `TEHAS_CYCLE_LOGIN`).
- About 15 "is an app set" branches, six blocks minting into `GH_TOKEN`
  (`src/run.rs`, `src/dev.rs`, `src/plan/start.rs`, `src/ids.rs`,
  `cycle/src/work.rs`, `dispatch/src/read/run.rs`), seven `gh api user`
  fallbacks for the bot login.
- `TEHAS_MILLWRIGHT_LOGIN` must differ from the bot (`settings/load.rs:536`):
  grants such as `tehas:next` are trusted because the bot cannot set them.
- `tehas setup` takes an app or a token, never the cycle token. Drift: the
  2026-10-24 spec and `instances/example/optional.env` disagree with the code.

tehas-industry:

| Identity | Settings / secrets | Used by | State |
| --- | --- | --- | --- |
| Factory app | per factory `instance.env` triple, key `INDUSTRY_GITHUB_APP_KEY` | create, upgrade, millwright slug | live |
| Industry app | `INDUSTRY_GITHUB_APP_{ID,INSTALLATION,KEY}` in `industry.env` | `industry upgrade`, skills fetch | live; key name clashes with the factory key; init never asks the IDs |
| Workshop app | `[workshop] app_id/installation/login`, `INDUSTRY_WORKSHOP_{APP_KEY,CLIENT_ID,CLIENT_SECRET}` | chat millwright, user sign-in, settings clone, engineer | live; old `[foreman]` names still read |
| Concierge app | `[concierge]`, `INDUSTRY_CONCIERGE_APP_KEY` | `concierge create` labels | dead (key pushed, unread) |
| Host app | `INDUSTRY_HOST_APP_*` | nothing | planned only |
| Millwright token | `[millwright] login`, `INDUSTRY_MILLWRIGHT_TOKEN` | `industry-millwright.service` | user token, same login as the workshop app |
| Front OAuth app | `[front] client_id`, `INDUSTRY_OAUTH_CLIENT_SECRET` | front | front unshipped |

Token minting exists four times (`industry/src/github_app.rs` over curl,
`workshop/src/github.rs` twice, `front/src/github.rs`); JWT signing once
(`github-app/src/lib.rs`). Every app config holds exactly one installation ID.

Not GitHub app identities, kept as they are: the settings deploy key made by
`industry init`, `[[app]]` `INDUSTRY_DEPLOY_TOKEN`, CI secrets
(`INDUSTRY_MINISIGN_SECRET_KEY`, `GENERIC_NAMES`, `INDUSTRY_RELEASE_TOKEN`).

## Goals

1. One app per industry acts for: factory polls and cycles, the millwright
   (batch and chat), workshop user sign-in, the engineer, industry upgrade,
   the settings clone, skills fetch. One `<slug>[bot]` on GitHub **(owner)**.
2. A standalone factory: one app, same settings, same wizard **(owner)**.
3. Configuration is the app ID and its private key. Everything else is looked
   up (call):
   - login: `GET /app` → `<slug>[bot]`;
   - installation: `GET /repos/{owner}/{repo}/installation` per repository,
     cached by owner;
   - bot user id for the git identity: `GET /users/<slug>[bot]`.
4. A wizard creates the app with GitHub's app manifest flow and finds the
   installation itself. The owner's part: open one link, click Create, paste a
   code, click Install **(owner)**.
5. One token minter in industry, one in tehas.

## Non-goals

- Machine user accounts. GitHub has no API to create one, and the user-token
  path is removed (below).
- Webhooks. Polling stays; the manifest turns the hook off.
- Release access for outside adopters (see Open points).

## Anti-goals

- A second identity creeping back for "just this one function".
- A cycle's agent able to grant itself work (see The self-grant guard).
- The private key reaching a cycle's container. Today's rule stays.
- Any industry detail in the public tehas repository: tehas issues and PRs for
  this work are worded as standalone factory refactoring (owner's standing
  rule, 2026-11-09).

## Settings after

tehas, `instance.env`:

| Setting | |
| --- | --- |
| `TEHAS_GITHUB_APP_ID` | required |
| key `~/.config/tehas/github-app.pem` | required, mode 600 (or `TEHAS_GITHUB_APP_KEY`) |

Removed: `TEHAS_GITHUB_APP_INSTALLATION`, `TEHAS_BOT_LOGIN`,
`TEHAS_MILLWRIGHT_LOGIN`, `GH_TOKEN` in `~/.config/tehas/env`,
`GH_CYCLE_TOKEN`, `TEHAS_CYCLE_LOGIN`, `TEHAS_GH_TOKEN` as a setting (it may
remain as the internal hand-off from dispatcher to children). A factory that
still names them gets a refusal naming the replacement, the way
`TEHAS_FIXER_LOGIN` is refused now (call).

The millwright is the bot. Code that asks "is this the millwright?" asks "is
this the bot?" (`accounts.rs`, `cycle/gives.rs`, `dispatch/decide.rs`), and the
check that the two differ is removed.

tehas-industry:

- `industry.toml`: `[github] app_id = <n>` (call: name). One section for the
  whole industry.
- secret `INDUSTRY_GITHUB_APP_KEY` in `industry.env`: this app's key, nothing
  else. `INDUSTRY_GITHUB_CLIENT_ID` / `_CLIENT_SECRET` for workshop sign-in,
  returned by the manifest conversion.
- `factory create` writes `TEHAS_GITHUB_APP_ID` into the factory and pushes
  the key, as now. No per-factory app IDs or key layers.

Removed: per-factory app triples, `INDUSTRY_GITHUB_APP_INSTALLATION`,
`[workshop] app_id/installation/login`, `INDUSTRY_WORKSHOP_*`,
`[concierge] app_id/installation/login`, `INDUSTRY_CONCIERGE_APP_KEY`,
`[millwright] login`, `INDUSTRY_MILLWRIGHT_TOKEN`, `[foreman]` and
`INDUSTRY_FOREMAN_*`, `GH_TOKEN` in `industry.env`, `[front] client_id` and
`INDUSTRY_OAUTH_CLIENT_SECRET` (the front uses the app's client ID if it ever
ships), the planned `INDUSTRY_HOST_APP_*`. Old names are refused with the
replacement named, not silently read (call).

The existing memory note "industry must allow per-factory apps" is superseded
by goal 1 (owner, 2026-11-10).

## App permissions

The union of what the factory and workshop apps hold today. Repository
permissions, everything else no access:

| Permission | Access |
| --- | --- |
| Contents | Read and write |
| Issues | Read and write |
| Pull requests | Read and write |
| Metadata | Read-only |
| Actions | Read-only |
| Checks | Read-only |
| Commit statuses | Read-only |

Workflows stays no access, so no cycle can write `.github/workflows/`. No
Administration, no organisation permissions, no events. "Request user
authorization (OAuth) during installation" off; the user sign-in uses the
app's client ID and secret with a callback URL on the workshop domain.

If the builder finds a read the workshop or engineer needs that is not here
(for example organisation members for sign-in), it is added to this table and
to the manifest, not to a second app.

## The self-grant guard

Today tehas trusts a work grant (`tehas:next`, blocks, gives) because it was
not set by the bot. With one identity the millwright is the bot, and a cycle's
token is a token of the same app (call, the design below):

1. A cycle's narrowed token loses Issues: it holds Contents write and Pull
   requests write on `TEHAS_REPO` only (`console/src/github.rs`, `narrowed`).
   A cycle can push and work its pull request, and cannot label an issue.
2. pi-rukas in a cycle creates issues and edits their bodies today
   (`gh issue create`, `gh issue edit --body-file`). These go through a host
   relay: the cycle's `gh` shim forwards `issue create`, `issue edit` (body,
   title) and `issue comment` to a host-side verb that runs them with the full
   token and refuses label, assignee and state changes. The relay is the only
   new surface; it is a security change under tehas AGENTS.md rule 4.
3. Planning turns and sessions that are given `state/github` today get the
   narrowed token too, unless the builder finds one that needs labels; then it
   goes through the same relay.
4. Host processes (dispatcher, millwright, workshop) hold the full token.

Pull request labels: GitHub lets Pull requests write label a pull request. A
grant on a pull request (if any exist) must be checked the same way; the
builder lists which labels tehas trusts on pull requests and either moves them
behind the relay or confirms none grant work.

### Comment markers (call)

tehas also trusts comments by author: a fresh
`<!-- tehas:millwright issue=N action=change|retry -->` lifts a park's hold
(`dispatch/src/decide.rs` `park_holds`, matched by login in
`dispatch/src/apply/start.rs` `change_note`). With one identity, authorship
no longer separates a host process from a cycle. Trust moves from "who wrote
it" to "only host processes can write it":

5. The relay refuses any body containing `<!-- tehas:` (any marker, not only
   the millwright's). A cycle has no other way to comment on an issue.
6. Comments a cycle can still post itself, on its own pull request through
   Pull requests write, are never read as markers: marker parsing reads issue
   comments only, or skips pull request comments whose author is the bot and
   whose body was not written by the host. The builder picks whichever the
   code already allows; both close the hole.
7. Host code that quotes agent output into a comment (dispatcher park
   reasons, review summaries) neutralises `<!-- tehas:` in the quoted text
   (for example to `<!-- tehas‐` with a non-ASCII hyphen) before posting.
8. The industry millwright (`crates/industry/src/millwright.rs`) stops
   telling "me" from "the bot" by login. It recognises its own comments by
   the millwright marker, which by 5 to 7 only a host process can write, and
   its refusal to run when the two logins match is removed.

No HMAC and no comment-ID ledger: the marker rule is enough once cycles
cannot write markers, and it keeps state out of the factory.

### Agents on the host (call)

The chat millwright's agent (`crates/workshop/src/watch.rs` `keep_token`)
and the engineer are language-model agents driven by people in chat. They do
not get the full token. The single minter takes an optional scope
(repositories and permissions), as tehas's `narrowed` already does:

- chat millwright and engineer: Issues and Pull requests write, Contents
  read, on the factory repositories and backlogs;
- a second scoped token, Contents write on the settings repository only, for
  priority pull requests.

Full, unscoped tokens are for non-agent host code only: the dispatcher's own
calls, `factory create`, `industry upgrade`, the settings pull.

## The wizard

One flow, two entry points: `industry init` (an industry) and `tehas setup`
(a standalone factory). Run in the host's shell over ssh; the browser is on
the owner's own machine **(owner)**.

1. Ask: create a new app, or use an existing one (ID + path to key).
2. New app. Ask the owner (organisation or user account) and the app name
   (default `<owner>-industry`, or `<repo>-factory` for a standalone factory).
   Build the manifest:
   - `name`, `url` (the owner's GitHub page), `hook_attributes.active: false`;
   - `default_permissions` from the table above, `default_events: []`;
   - `public: false` unless the owner says the industry spans more than one
     account (installing on a second organisation needs a public app);
   - `callback_urls`: the workshop sign-in URL if the domain is known, else
     empty with a note that sign-in needs it added later;
   - `redirect_url`: a page that shows the returned `code` (below).
3. Print one link. The owner opens it, logs in if asked, reviews the
   permissions and clicks Create. GitHub redirects with `?code=...`; the
   owner pastes the code into the wizard (codes last one hour).
4. `POST /app-manifests/{code}/conversions` (no auth; `gh api` works). Keep
   `id`, `slug`, `pem`, `client_id`, `client_secret`. Write the key at mode
   600 straight into the credstore (industry) or `~/.config/tehas/` (factory);
   never echo it.
5. Print `https://github.com/apps/<slug>/installations/new`. The owner
   installs on the organisation with "All repositories" (default advice) or
   picks repositories.
6. Poll `GET /app/installations` with a JWT (curl, `Authorization: Bearer`:
   `gh` cannot send app JWTs) until the installation appears, at most 10
   minutes. Then check every repository the configuration names (factory
   repos, improve/review/release repos, settings repo, backlog repos, the
   tehas release repo while it is private) with
   `GET /repos/{o}/{r}/installation`, and list any it cannot reach with the
   link to fix it.
7. Write `app_id` (industry.toml via the settings repo PR the init already
   makes, or `instance.env`), and set the git identity
   `<id>+<slug>[bot]@users.noreply.github.com`.
8. End with `tehasbot github-token --check` / `industry github check`: one
   mint, the login, the permissions, reach per repository. Never the token.

How the browser receives the manifest is left to the builder, with this
constraint: one link to open, one code to paste back, nothing to install on
the owner's machine. The manifest flow needs a form POST of the manifest to
`https://github.com/organizations/<org>/settings/apps/new` (or
`/settings/apps/new` for a user); candidates are a small static page served
from a fixed public URL that posts a manifest passed in the URL fragment, or
an ssh port forward to a one-shot local page. The `redirect_url` can point at
the same page, which shows the code to copy.

Re-running the wizard on a configured host checks reach and offers to add
missing repositories; it never makes a second app silently.

## Migration

- **The tehas-app industry** keeps `tehas-app-bot` (App ID 5452597) **(owner)**.
  Its permissions already match the table. It becomes the millwright and the
  workshop identity; `tehas-app-millwright` is uninstalled and deleted after
  the switch. Existing installation 174742089 covers all `tehas-app`
  repositories.
- **trail-openers** keeps `to-industry` (5476986) and retires
  `to-millwright` (5531526) (call, by analogy; confirm with the owner before
  deleting anything). Its settings move off `[foreman]`.
- The wizard's "use an existing app" path does both; the workshop's
  client ID and secret are generated on the kept app's settings page by hand
  (the one manual step of migration).
- Order (call: no hard cut for app users, so a self-upgrade never stops a
  factory):
  1. Release pair A reads the new settings and still accepts the old app
     settings, ignoring the obsolete ones with one warning line each
     (`TEHAS_GITHUB_APP_INSTALLATION`, `TEHAS_BOT_LOGIN`,
     `TEHAS_MILLWRIGHT_LOGIN`, `[workshop]`/`[foreman]`/`[concierge]` app
     fields, `INDUSTRY_WORKSHOP_*`). A factory on an app keeps working
     through the upgrade with no settings change.
  2. Drain running cycles; apply the new settings; recreate factories;
     check; delete the retired apps. History written by the retired bots
     stays as it is.
  3. Release pair B refuses the obsolete names, naming the replacement.
- The user-token path (`GH_TOKEN`, `GH_CYCLE_TOKEN`, `TEHAS_CYCLE_LOGIN`,
  `INDUSTRY_MILLWRIGHT_TOKEN`) is removed in pair A with a refusal that
  points to the wizard (call). Our deployments do not use it. Outside users
  of a standalone factory on a user token get the refusal and a CHANGELOG
  entry; there is no warning release for them.
- Accounts (checked 2026-11-10): the tehas-app industry is all in `tehas-app`,
  trail-openers' in `trail-openers`. Each industry is one account, so both
  apps stay private and one installation each covers everything.

## Release pairing

The work ships as a tehas release and an industry release together. tehas
gets standalone issues: "the factory acts as one app" (settings shrink,
lookups, minter dedup, `tehas setup` wizard, token fallback removal,
narrowed-token guard and relay). The industry epic holds the whole plan.

## Open points

- **Release access for outside adopters.** Today our apps reach the private
  `tehas-app/tehas` and `tehas-app/tehas-industry` releases because they are
  ours. An outside industry's app cannot. Not solved here.
- **Workshop sign-in callback** when the domain is not known at init: added
  on the app's settings page by hand, or the wizard updates it later (GitHub
  has no API to edit an app's settings; a manual step either way).
- **Key rotation**: a `--rotate` path in the wizard that points to the app's
  key page and swaps the key file. Small; builder's choice whether it is in
  the first release.

## Left to the builder

The wizard's browser hand-off (above), crate layout for the single minter,
the name of the industry settings section, the cache lifetime of looked-up
installations and the login, and the exact refusal messages.
