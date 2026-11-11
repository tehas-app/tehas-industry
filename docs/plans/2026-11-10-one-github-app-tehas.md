# One GitHub App: tehas (release pair A) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A tehas factory acts as one GitHub App configured by its ID and key alone, the millwright is that app, cycles cannot grant themselves work, and `tehas setup` can create the app.

**Architecture:** `console/src/github.rs` stays the only minter; it gains installation and login lookups cached under `state/github/`. The settings loader fills the bot login from that cache, so `TEHAS_BOT_LOGIN` and `TEHAS_MILLWRIGHT_LOGIN` stop being settings. A cycle's token loses Issues write; its issue writes go to the host through a file relay that refuses labels and `<!-- tehas:` markers.

**Tech Stack:** Rust (console workspace), POSIX sh (host and sandbox shims), shellcheck, `cargo test`, `scripts/test.sh`.

**Spec:** tehas-industry `docs/specs/2026-11-10-one-github-app.md`. Repo: `tehas-app/tehas`. The industry half is `2026-11-10-one-github-app-industry.md`; both ship as one release pair.

## Global Constraints

- Public repo: issues, PRs, commits and docs in tehas say nothing of industry, the workshop or the host's other products. Word every tehas issue as standalone factory refactoring (owner rule 2026-11-09).
- The private key never reaches a container; a cycle gets a narrowed token only (AGENTS.md rule 4; the relay is a security change under it, say so in its PR).
- Pin by version, never by hash.
- Mint app tokens over curl with `Authorization: Bearer`, the JWT on stdin; never `gh` with a JWT.
- Pair A accepts the obsolete app settings `TEHAS_GITHUB_APP_INSTALLATION`, `TEHAS_BOT_LOGIN`, `TEHAS_MILLWRIGHT_LOGIN` with one warning line each, ignoring their values. Pair A refuses `GH_TOKEN` (as the factory's credential), `GH_CYCLE_TOKEN`, `TEHAS_CYCLE_LOGIN` with: `<NAME> is no longer used: the factory acts as a GitHub App. Run tehas setup --new-app or give --app-id and --app-key-file.`
- Narrowed cycle token, exactly: `{"repositories":["<name>"],"permissions":{"contents":"write","pull_requests":"write","issues":"read"}}`.
- App permissions in docs and the manifest: Contents RW, Issues RW, Pull requests RW, Metadata R, Actions R, Checks R, Commit statuses R; Workflows none; no events; webhook inactive.
- Plain factual copy in docs and messages; no slogans.

## Review Focus

1. A cycle running past one hour after the switch: the renewer keeps the narrowed token fresh and issue writes still go through the relay (pinned in Task 5).
2. The installation lookup failing (app not installed on `TEHAS_REPO`): every command says which repo and the install link, never a bare 404 (Task 2).
3. A body that carries a marker inside a code block or quoted email: the relay refuses it with a message that says why, not a silent drop (Task 5).
4. An old `instance.env` with all three obsolete app settings: the factory starts, warns three times, and acts as the looked-up login even when `TEHAS_BOT_LOGIN` disagrees (Task 1).
5. The manifest code pasted as the full redirect URL rather than the bare code (Task 7).

---

### Task 1: Settings shrink to the app ID

**Files:**
- Modify: `console/core/src/settings/rules.rs:243-273` (rules for the app and token names)
- Modify: `console/core/src/settings/load.rs:494-503` (all-three-or-none), `:536-549` (millwright differs), `:82-84`, `:1151` (refusal pattern to copy)
- Modify: `console/core/src/accounts.rs:30-47` (`CYCLE_LOGIN`, `factorys`)
- Modify: `instances/example/optional.env:517-519`, `instances/example/instance.env`
- Test: `console/core/src/settings/` tests next to `load.rs`

**Interfaces:**
- Produces: `settings::bot_login(home: &Path) -> Option<String>` reading `state/github/login` (one line, `<slug>[bot]`); the loader sets env `TEHAS_BOT_LOGIN` and `TEHAS_MILLWRIGHT_LOGIN` to it after loading, overriding any instance value.
- Produces: `accounts::factorys(login: &str, bot: &str) -> bool` (cycle argument removed).

- [ ] **Step 1: Write failing tests**
  - `obsolete_app_settings_warn_and_are_ignored`: instance with `TEHAS_GITHUB_APP_ID=1`, `TEHAS_GITHUB_APP_INSTALLATION=2`, `TEHAS_BOT_LOGIN=old[bot]`, `TEHAS_MILLWRIGHT_LOGIN=mw[bot]`, `state/github/login` = `new[bot]` → loads; stderr has three lines each containing the name and `is no longer used`; env `TEHAS_BOT_LOGIN == "new[bot]"` and `TEHAS_MILLWRIGHT_LOGIN == "new[bot]"`.
  - `token_settings_are_refused`: each of `GH_TOKEN` (in `~/.config/tehas/env`), `GH_CYCLE_TOKEN`, `TEHAS_CYCLE_LOGIN` → load fails with the exact refusal text from Global Constraints, exit 78.
  - `app_id_is_required`: no `TEHAS_GITHUB_APP_ID` → refusal naming `tehas setup`.
  - `millwright_may_be_the_bot`: the old "must differ" case now loads.
- [ ] **Step 2: Run** `cargo test -p tehas-core settings` — expect the four to FAIL.
- [ ] **Step 3: Implement** in `load.rs`/`rules.rs`; delete the all-three rule and the differs rule; `factorys` drops the cycle login and its callers (`pr_title.rs:345`, `dispatch/poll.rs:283`, `refresh.rs:293`, `dispatch/settings.rs:124`, `cycle/apply.rs:766`) pass only the bot.
- [ ] **Step 4: Run** `cargo test --workspace` — PASS.
- [ ] **Step 5: Commit** `git add <the files above>` (exact paths, never `-A`); message `Settings: the factory is named by its app ID alone`.

### Task 2: Installation and login are looked up

**Files:**
- Modify: `console/src/github.rs` (`App`, `mint`, `NEEDS`, `check`, `main`, `USAGE`)
- Test: `console/src/github.rs` tests module

**Interfaces:**
- Produces: `pub struct App { pub id: String, pub key: PathBuf }`.
- Produces: `App::installation(&self, repo: &str, dir: &Path) -> Option<String>`: `GET /repos/{repo}/installation` with the JWT, cached in `dir/installation` as `<owner> <id>`; reused while the owner matches.
- Produces: `App::login(&self, dir: &Path) -> Option<String>`: `<slug>[bot]` from `GET /app`, cached in `dir/login`.
- Produces: `App::mint(&self, installation: &str, narrow: Option<&str>) -> Option<Vec<u8>>`.
- Produces: `tehasbot github-token --login` prints the login. `NEEDS = ["TEHAS_HOME", "TEHAS_GITHUB_APP_ID", "TEHAS_REPO"]`.

- [ ] **Step 1: Failing tests** (curl stubbed through `TEHAS_GITHUB_API` at a fake, as the module's tests do now):
  - `installation_is_looked_up_once_per_owner`: two calls, one fake request; the file holds `acme 77`.
  - `another_owner_looks_up_again`.
  - `not_installed_says_the_repo_and_the_link`: fake 404 → None; stderr contains `acme/widget` and `https://github.com/apps/<slug>/installations/new`.
  - `login_is_the_slug_with_bot`: fake `{"slug":"acme-industry"}` → `acme-industry[bot]`, kept in `login`.
- [ ] **Step 2: Run** `cargo test -p tehas github::` — FAIL.
- [ ] **Step 3: Implement.** `token()` asks `installation(TEHAS_REPO)` first; `mint` takes it. Every mint also refreshes `login` when the file is absent.
- [ ] **Step 4: Run** `cargo test -p tehas github::` — PASS.
- [ ] **Step 5: Commit** `Lookups: the app's installation and login come from GitHub`.

### Task 3: One token path for host commands

**Files:**
- Modify: `console/src/github.rs` (add `token_env`)
- Modify: `console/src/run.rs:122`, `console/src/dev.rs:413`, `console/src/plan/start.rs:187`, `console/src/ids.rs:150-159`, `console/cycle/src/work.rs:507-567`, `console/dispatch/src/read/run.rs:531-544`
- Modify: the `gh api user` fallbacks: `dispatch/src/read/build.rs:189-194`, `decide.rs:392-401`, `poll.rs:279`, `refresh.rs:203-211`, `protolab/build.rs:100-103`, `pr_title.rs:264-268`, `setup.rs:943-956`
- Modify: `host/env.sh:20,32-35`, `lib/github-app.sh`, `host/shim/gh:29-39`, `console/core/src/sandbox.rs:96-135,561-566`
- Modify: `console/src/setup.rs:845-864` (`act_as_the_app` duplicate of `lib/github-app.sh`)

**Interfaces:**
- Consumes: Task 2 `App`.
- Produces: `github::token_env() -> Result<String, u8>`: a token with ≥10 minutes left, the error already said on stderr.

- [ ] **Step 1: Failing test** `every_host_command_uses_token_env`: `cargo test` for each touched command's existing test, plus a grep test in `console/tests/console.rs` asserting no source file outside `github.rs` contains `TEHAS_GITHUB_APP_ID` branching (`"if"` on that name) or `"gh api user"`.
- [ ] **Step 2: Run** — FAIL (sites still branch).
- [ ] **Step 3: Implement.** Replace the six blocks with `token_env()?`; delete the PAT branches and the `gh api user` fallbacks (the bot is `TEHAS_BOT_LOGIN`, always set by Task 1). `env.sh` no longer sources `GH_TOKEN`; `lib/github-app.sh` loses its `if`. `setup.rs` calls the shared env setup instead of its copy.
- [ ] **Step 4: Run** `cargo test --workspace && scripts/test.sh` — PASS, shellcheck clean.
- [ ] **Step 5: Commit** `One token path: every command asks the app's minter`.

### Task 4: The cycle's token loses Issues write

**Files:**
- Modify: `console/src/github.rs:294-305` (`narrowed`)
- Test: `a_cycles_token_is_narrowed_to_the_product_and_what_a_cycle_writes` (existing, `github.rs:668`)

- [ ] **Step 1: Change the test** to expect the exact body in Global Constraints (`"issues":"read"`).
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** the one-word change; planning turns and sessions mounted with `state/github` (`sandbox.rs:96-102`) get `state/github-cycle` instead.
- [ ] **Step 4: Run** `cargo test -p tehas github:: && cargo test -p tehas-core sandbox` — PASS.
- [ ] **Step 5: Commit** `Cycles read issues and cannot label them`.

### Task 5: The issue relay

**Files:**
- Create: `console/cycle/src/relay.rs`
- Modify: `console/cycle/src/work.rs` (start the relay beside `renewer`, mount its directory)
- Modify: `console/core/src/sandbox.rs` (mount `$run/relay` read-write at `/run/tehas/relay`)
- Modify: `host/sandbox/gh-shim` (forward three verbs)
- Test: `console/cycle/src/relay.rs` tests, `test/gh_shim_test.sh`

**Protocol (fixed here):** the shim makes `/run/tehas/relay/req.<pid>/` with `args` (arguments, NUL-separated, starting at the verb) and, for `--body-file`/`-F`, the file copied to `body`; it then creates `req.<pid>/ready`. The host answers in `res.<pid>/` with `out`, `err`, `rc`, then `res.<pid>/done`. The shim waits up to 120 s (`TEHAS_RELAY_WAIT`), then exits 1 with `gh-shim: the host did not answer the relay`.

**Interfaces:**
- Produces: `relay::allowed(args: &[String], body: Option<&str>, repo: &str) -> Result<Vec<String>, String>` (the argv to run, or why not).
- Produces: `relay::serve(dir: &Path, repo: &str, stop: &AtomicBool)`, polling every 500 ms, running `gh` with the host's full token.

Rules: verbs `issue create`, `issue edit`, `issue comment` only. Allowed flags: `--title/-t`, `--body/-b`, `--body-file/-F` (served from `body`), `--repo/-R` equal to `TEHAS_REPO`, the issue number. Refused with the flag named: any label, assignee, milestone, project, state, `--add-*`, `--remove-*`, `--delete-last`, `--edit-last`. Refused: any `--body`/`body` containing `<!-- tehas:`, message `gh-shim: the relay refuses text with a tehas marker (<!-- tehas:)`.

- [ ] **Step 1: Failing tests** in `relay.rs`:
  - `create_with_title_and_body_runs` → `Ok` argv.
  - `labels_are_refused` (`--label x`, `--add-label x`) → `Err` containing `--label` / `--add-label`.
  - `another_repo_is_refused`.
  - `a_marker_anywhere_is_refused`: body ``"text\n```\n<!-- tehas:millwright issue=3 action=change -->\n```"`` → `Err` with the exact message.
  - `serve_answers_a_request` (temp dir, stub `gh` via `TEHAS_GH_BIN`) → `res.<pid>/rc` is `0`, `done` exists.
  - `test/gh_shim_test.sh`: `gh issue comment 3 --body hi` with a fake host loop answers `rc 0`; `gh issue view 3` is not relayed; no answer in `TEHAS_RELAY_WAIT=1` → exit 1 with the message.
  - `a_relay_outlives_the_first_token` in `work.rs` tests: with the renewer at a 1 s period (seam), a request after two renewals still runs with the current token.
- [ ] **Step 2: Run** `cargo test -p tehas-cycle relay && sh test/gh_shim_test.sh` — FAIL.
- [ ] **Step 3: Implement.** The relay thread stops when the cycle ends; requests left are answered `rc 1`.
- [ ] **Step 4: Run** both, plus `scripts/test.sh` — PASS.
- [ ] **Step 5: Commit** `Relay: a cycle's issue writes go through the host`; the PR body names AGENTS.md rule 4.

### Task 6: Markers only host code writes

**Files:**
- Create: `console/core/src/text.rs` `disarm` (or the existing text module if one is in core; keep one)
- Modify: every host builder that puts agent or cycle text into a comment. Step 1 makes the list; known so far: `cycle/src/start.rs:331` `tell(why)`, `cycle/src/conflict.rs:65` `note`, `cycle/src/scratch.rs:57` `note`, `console/src/improve/body.rs:176` `comment`, park reasons in `dispatch/src/apply/`.
- Modify: `dispatch/src/apply/start.rs:373` `change_note`, `dispatch/src/questions.rs` `answer`, `dispatch/src/finish.rs`: with bot == millwright, a marker by the bot counts; nothing else changes.

**Interfaces:**
- Produces: `text::disarm(s: &str) -> Cow<'_, str>`: replaces `<!-- tehas:` with `<!-- tehas‐` (U+2010).

- [ ] **Step 1: Inventory.** `rg -n 'issue comment|/comments|comment_body|gh_comment' console/ --type rust` and list every site whose body includes text from an agent, a cycle record or a PR. Checkable result: the list goes in the commit message.
- [ ] **Step 2: Failing tests:** `disarm_breaks_every_marker`; for each listed builder, `<builder>_disarms_agent_text` with agent text `"<!-- tehas:millwright issue=5 action=retry -->"` → output does not contain `<!-- tehas:`; `a_bot_marker_lifts_a_hold` in `start.rs` tests (author = bot = millwright → `Some`).
- [ ] **Step 3: Run** `cargo test --workspace` — FAIL.
- [ ] **Step 4: Implement**; wrap each listed site.
- [ ] **Step 5: Run** — PASS. **Commit** `Markers: only host code can write one`.

### Task 7: `tehas setup` takes an app or makes one

**Files:**
- Modify: `console/src/setup.rs:41,331-339,441,529-603,713-733,847,893-975,1074`
- Create: `console/src/setup/manifest.rs`
- Test: `console/src/setup/manifest.rs` tests, existing setup tests

**Interfaces:**
- Consumes: Task 2 lookups.
- Produces: flags `--app-id <n> --app-key-file <path>` (existing app) and `--new-app [--app-owner <org|user>] [--app-name <name>]`; `--token-file` refused with the Task 1 text; `--app-installation` accepted, warned, ignored.
- Produces: `manifest::json(name: &str, owner_url: &str, redirect: &str) -> String`, `manifest::form_url(owner: &str, is_org: bool) -> String`, `manifest::data_link(manifest: &str, action: &str, state: &str) -> String`, `manifest::code_of(pasted: &str) -> Option<String>`.

Browser hand-off (plan decision): a `data:text/html` link the owner pastes into their browser's address bar; it holds a form that posts `manifest` and `state` to `form_url` on load. The wizard also writes the same HTML to `~/.config/tehas/new-app.html` for a browser that refuses data links. `redirect_url` is `https://github.com/<owner>`; the code is read from the pasted URL or the bare code.

Flow: as spec "The wizard" steps 1–8, with `POST /app-manifests/{code}/conversions` over curl (no auth); key written mode 600 to `~/.config/tehas/github-app.pem`; poll `GET /app/installations` every 5 s up to 10 min; check reach of `TEHAS_REPO` and each set `TEHAS_*_REPO`; write `TEHAS_GITHUB_APP_ID`; git identity `<id>+<slug>[bot]@users.noreply.github.com`; end with `tehasbot github-token --check`.

- [ ] **Step 1: Failing tests:** `manifest_has_the_permissions_and_no_hook` (parse JSON: `hook_attributes.active == false`, `default_events == []`, the seven permissions exact, no `workflows`); `org_and_user_form_urls` (`https://github.com/organizations/acme/settings/apps/new`, `https://github.com/settings/apps/new`); `data_link_posts_on_load` (decoded HTML has `method="post"`, the action, a `manifest` field equal to the JSON, `submit()` on load); `code_from_url_or_bare` (`https://github.com/acme?code=abc123&state=s` → `abc123`; `abc123` → `abc123`; `https://x?state=s` → None); `conversion_writes_key_600_and_id` (fake API answer `{"id":9,"slug":"acme-factory","pem":"-----BEGIN…"}`) → file mode 0600, instance has `TEHAS_GITHUB_APP_ID=9`, stdout has no `BEGIN`.
- [ ] **Step 2: Run** `cargo test -p tehas setup` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS. Then a manual check in headless Chrome (Playwright): open the data link with the form's action pointed at a local echo server; the server receives a POST with `manifest`. Record the result in the PR.
- [ ] **Step 5: Commit** `Setup: make the factory's GitHub App, or take one`.

### Task 8: Docs and the record

**Files:**
- Modify: `host/docs/github-app.md` (wizard first; manual click-through second, now "one app, ID and key"; drop "one app per factory is the safe choice" in favour of "one app for everything this factory does")
- Modify: `docs/specs/2026-10-24-github-app.md` (a superseded note at the top pointing to the manual page; fix `state/github/token`)
- Modify: `host/docs/operating.md:2052-2074` (the millwright is the bot), `host/docs/bootstrap.md:372-406`, `README.md` setup lines, `CHANGELOG.md` (removals and refusals, pair A)
- Modify: `install.sh:1181` (drop the retired `github-token` special case)

- [ ] **Step 1:** `rg -n 'GH_CYCLE_TOKEN|TEHAS_CYCLE_LOGIN|APP_INSTALLATION|TEHAS_BOT_LOGIN|GH_TOKEN' host/docs docs README.md instances` — every hit is either removed or describes the refusal.
- [ ] **Step 2:** `scripts/test.sh` (docs lint) — PASS.
- [ ] **Step 3: Commit** `Docs: one GitHub App, made by tehas setup`.

### Release

- [ ] File the tehas issues, one per task group (1–3, 4–6, 7–8), worded as factory refactoring with no other product named.
- [ ] Tag the release only together with the industry release of the same pair (industry plan, "Release pair A").
