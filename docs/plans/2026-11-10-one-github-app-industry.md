# One GitHub App: tehas-industry (release pair A, migration, pair B) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An industry acts on GitHub as one app (`[github] app_id` plus `INDUSTRY_GITHUB_APP_KEY`) for factories, the millwright, the workshop, the engineer, upgrades and the settings clone, and `industry init` can create it.

**Architecture:** The `github-app` crate becomes the one place for app logic: JWT, the token request body with an optional scope, the token answer, and the installation lookup by repository. The two transports stay (curl through `Runner` for the host CLI; hyper for workshop and engineer), each a thin caller of those functions; the front's third minter goes. Settings collapse to one `[github]` section; the other app fields warn and are ignored in pair A, refused in pair B.

**Tech Stack:** Rust workspace (`crates/*`), systemd-creds credstore, `cargo test`, the fake GitHub in `crates/workshop/tests/fake_github`.

**Spec:** `docs/specs/2026-11-10-one-github-app.md`. The tehas half: `docs/plans/2026-11-10-one-github-app-tehas.md`.

## Global Constraints

- One identity: no task adds a second app, a user token or a per-factory app.
- JWT to curl on stdin, `Authorization: Bearer`; never `gh` with a JWT (AGENTS.md rule 5: no secret on a command line, no key or token in a log or `Debug`).
- Secrets: `INDUSTRY_GITHUB_APP_KEY` (base64 of the pem, this app's only), `INDUSTRY_GITHUB_CLIENT_ID`, `INDUSTRY_GITHUB_CLIENT_SECRET`. Setting: `[github] app_id = <u64>` in `industry.toml`.
- Pair A: warn once per name and ignore: `INDUSTRY_GITHUB_APP_ID`, `INDUSTRY_GITHUB_APP_INSTALLATION`, per-factory `TEHAS_GITHUB_APP_INSTALLATION`/`TEHAS_BOT_LOGIN`/`TEHAS_MILLWRIGHT_LOGIN`, `[workshop] app_id/installation/login`, `[foreman]`, `INDUSTRY_FOREMAN_*`, `INDUSTRY_WORKSHOP_APP_KEY` (read as the app key when `INDUSTRY_GITHUB_APP_KEY` is absent, with the warning), `INDUSTRY_WORKSHOP_CLIENT_ID/_SECRET` (same fallback), `[concierge] app_id/installation/login`, `INDUSTRY_CONCIERGE_APP_KEY`, `[millwright] login`, `[front] client_id`, `INDUSTRY_OAUTH_CLIENT_SECRET`. Refuse in pair A: `INDUSTRY_MILLWRIGHT_TOKEN`, `GH_TOKEN` in `industry.env` or a factory layer, a factory with no `[github]`. Warning text: `<name> is no longer used: industry acts as the app in [github]`.
- Scoped tokens: host LLM agents (chat millwright, engineer, batch millwright) get `{"permissions":{"issues":"write","pull_requests":"write","contents":"read","metadata":"read"}}` over the factory repos and backlogs; settings-repo writes use `{"repositories":["<settings repo>"],"permissions":{"contents":"write","pull_requests":"write"}}`. Unscoped tokens only in `factory create`, `industry upgrade`, the settings pull, skills fetch.
- No industry insight in tehas issues (see the tehas plan).
- Pin by version.

## Review Focus

1. An industry whose repos sit under two owners (not today's deployments): the lookup caches per owner and the wizard's reach check lists the second owner's repos as missing with the install link (Task 1, Task 7).
2. A token scoped to repositories the app is not installed on: GitHub answers 422; the message names the repos, not "no token" (Task 1).
3. The workshop running across a token expiry while a chat agent holds a scoped token in pi's `gh` config: `keep_token` refreshes the scoped one, not the full one (Task 4).
4. Old secrets layers on a deployed host with both `INDUSTRY_WORKSHOP_APP_KEY` and the new key: the new one wins, one warning (Task 2).
5. `industry init` re-run on a configured host: it checks reach and offers repairs, never creates a second app (Task 7).

---

### Task 1: One app logic in `github-app`

**Files:**
- Modify: `crates/github-app/src/lib.rs` (keep `jwt`, `key_pair`, `pem_of_base64`, `now`; replace `Credentials`/`credentials`)
- Modify: `crates/industry/src/github_app.rs` (curl transport)
- Modify: `crates/workshop/src/github.rs:640-760` (hyper transport: `Gh::new`, `token`, `read_token`)
- Delete: the minter in `crates/front/src/github.rs:63-90` (the front reads a token from the workshop's `Gh` if it ever ships; leave a one-line note)
- Test: `crates/github-app/src/lib.rs` tests, `crates/industry/tests/github_app.rs`, workshop fake GitHub tests

**Interfaces:**
- Produces: `pub struct App { pub id: u64, pub pem: String }` (Debug without `pem`); `App::from(id: u64, key_b64: &str) -> Result<App, String>`.
- Produces: `pub struct Scope { pub repositories: Vec<String>, pub permissions: BTreeMap<String, String> }`; `Scope::agents(repos: &[String]) -> Scope`, `Scope::settings_writer(repo: &str) -> Scope` with the Global Constraints values.
- Produces: `token_request(installation: u64, scope: Option<&Scope>) -> (String /*path*/, Option<serde_json::Value> /*body*/)`; `token_answer(body: &[u8]) -> Result<(String, u64 /*expires epoch*/), String>`; `installation_path(repo: &str) -> Result<String, String>`; `installation_answer(body: &[u8]) -> Result<u64, String>`; `login_answer(body: &[u8]) -> Result<String, String>` (`<slug>[bot]`).
- Produces (curl): `github_app::mint(r: &R, app: &App, repo: &str, scope: Option<&Scope>, now: u64) -> Result<String, String>` (looks up the installation of `repo`'s owner first, cached in-process).
- Produces (hyper): `Gh::new(app: App) -> Gh`; `Gh::token_for(&self, repo: &str, scope: Option<&Scope>) -> Result<String, String>` (cached per (owner, scope) until five minutes before expiry); `Gh::login(&self) -> Result<String, String>`. `read_token(repo)` becomes `token_for(repo, Some(&Scope{repositories:[name], permissions: wizard_permissions()}))`.

- [ ] **Step 1: Failing tests:** `token_request_with_and_without_scope` (path `/app/installations/7/access_tokens`; body None, or exactly the scope JSON); `token_answer_needs_token_and_expiry`; `installation_answer_reads_id` (`{"id":77}` → 77; `{}` → Err); `login_answer_adds_bot`; `scope_values_are_the_specs` (`agents` and `settings_writer` JSON equal to Global Constraints); `mint_looks_up_then_mints` (fake Runner: first curl `GET /repos/acme/w/installation`, second `POST …/77/access_tokens`, JWT only on stdin); `mint_422_names_the_repos` (fake 422 → Err containing the repo names); hyper: `token_for_caches_per_owner_and_scope` against the fake GitHub (add `GET /repos/{o}/{r}/installation` and `GET /app` to `fake_github/mod.rs`).
- [ ] **Step 2: Run** `cargo test -p github-app -p industry --test github_app -p workshop github` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS. `cargo clippy --workspace -- -D warnings` clean.
- [ ] **Step 5: Commit** (exact paths) `github-app: one app, installation looked up, scoped tokens`.

### Task 2: Settings: one `[github]`

**Files:**
- Modify: `crates/settings/src/lib.rs` — `GithubApp` (`:3984`), `Workshop` (`:891-903`), `Concierge` (`:1224-1249`), `Millwright` (`:1410-1433`), `Front` (`:5420-5425`), `[foreman]`/`[chat]` handling (`:118-133`), secret names (`:1123-1135`, `:1367`), `is_industry_env` (`:3866`), checks at `:3979-4040`, `:4184-4194`, `:5216-5227`; schema comment `:1-330`
- Modify: `crates/industry/src/host/creds.rs` (layers no longer merge a per-factory app key)
- Test: `crates/settings/src/` tests

**Interfaces:**
- Produces: `pub struct Github { pub app_id: u64 }`, `Settings.github: Option<Github>`; `settings::GITHUB_APP_KEY = "INDUSTRY_GITHUB_APP_KEY"`, `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`.
- Produces: `settings::obsolete(s: &Settings, secrets: &str) -> Vec<String>` (warning lines, Global Constraints text) and `settings::app_key(secrets: &str) -> Result<String, String>` (new name, else old workshop name with a warning).
- Removes: `Workshop.app_id/installation/login`, `Concierge.app_id/installation/login`, `Millwright.login`, `Front.client_id`, the factory `GithubApp` triple (a factory's `instance.env` gets `TEHAS_GITHUB_APP_ID` from `[github]` at create).

- [ ] **Step 1: Failing tests:** `github_section_reads_app_id`; `old_fields_warn_and_load` (a deployed-shape `industry.toml` with `[workshop] app_id/installation/login` and a factory triple → loads, `obsolete()` lists each name once); `foreman_section_warns`; `millwright_token_refused`; `factory_without_github_refused` (message names `[github]` and `industry github setup`); `app_key_prefers_new_name` (both present → new, no warning; old only → old, one warning); `concierge_outsider_check_gone`.
- [ ] **Step 2: Run** `cargo test -p settings` — FAIL.
- [ ] **Step 3: Implement.** Callers that read removed fields fail to compile; Tasks 3–5 fix them, so this task's commit compiles the settings crate and stubs callers to `s.github` minimally (no behaviour beyond what Tasks 3–5 test).
- [ ] **Step 4: Run** `cargo test -p settings && cargo build --workspace` — PASS.
- [ ] **Step 5: Commit** `Settings: one [github] app for the industry`.

### Task 3: Host commands on the app

**Files:**
- Modify: `crates/industry/src/create.rs:1084-1093,1138-1148,1607-1612,2037-2068,2258-2264,2341-2356,2444-2497,2574-2583`
- Modify: `crates/industry/src/host/upgrade.rs:153-183,328`, `crates/industry/src/host/release.rs`, `crates/industry/src/lifecycle.rs:769-773`
- Modify: `crates/industry/src/workshop.rs:1005-1030,1511-1533,1993-1997` (settings clone, key push)
- Modify: `crates/industry/src/concierge.rs:371-381,713-719` (labels via the industry app; no key pushed)
- Modify: `deploy/install:6-47` (bootstrap: `--app-id` + `--app-key-file`, or `--token-file` for the first download only, documented as such)
- Test: `crates/industry/tests/` (create, host_upgrade, workshop create)

**Interfaces:**
- Consumes: Task 1 `github_app::mint`, Task 2 `Settings.github`, `settings::app_key`.

- [ ] **Step 1: Failing tests:** `create_writes_only_the_app_id` (pushed `instance.env` has `TEHAS_GITHUB_APP_ID=<[github].app_id>` and none of the obsolete names, the pem pushed mode 0600, no `GH_TOKEN`); `create_passes_app_id_and_key_to_setup` (args `--app-id N --app-key-file …`, no `--app-installation`); `upgrade_mints_for_the_release_repo` (fake Runner sees the installation lookup for `tehas-app/tehas-industry`); `workshop_gets_no_key_file` (the workshop container receives no pem: it mints through the host-side `Gh`, see Task 4; if the workshop must mint itself, it receives the industry key and the test asserts mode 0600 instead — pick by reading `workshop.rs:1511`, write the matching test); `concierge_create_labels_with_the_app`.
- [ ] **Step 2: Run** `cargo test -p industry` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `Host: create, upgrade and the settings clone act as the app`.

### Task 4: Workshop and engineer on the app, scoped

**Files:**
- Modify: `crates/workshop/src/main.rs:425,603`, `crates/workshop/src/watch.rs` (`keep_token`), `crates/workshop/src/github.rs:764-842` (sign-in uses `GITHUB_CLIENT_ID/SECRET`), `:2013` `write_gh_config`
- Modify: `crates/engineer/src/main.rs:152-226`
- Test: workshop fake-GitHub tests, `crates/engineer` tests

**Interfaces:**
- Consumes: Task 1 `Gh::new(App)`, `Gh::token_for`, `Scope::agents`, `Scope::settings_writer`.
- Produces: `keep_token` writes `Gh::token_for(first_repo, Some(&Scope::agents(&repos)))` into pi's `gh` config; priority pull requests to the settings repo use `Scope::settings_writer`.

- [ ] **Step 1: Failing tests:** `chat_agent_token_is_scoped` (fake GitHub records the access_tokens body == `Scope::agents` JSON); `settings_pr_uses_settings_writer`; `keep_token_refreshes_the_scoped_token` (fake clock past expiry → second request carries the same scope); `sign_in_uses_client_secrets`; `engineer_token_is_scoped`.
- [ ] **Step 2: Run** `cargo test -p workshop -p engineer` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `Workshop and engineer act as the industry's app with scoped tokens`.

### Task 5: The batch millwright is the app

**Files:**
- Modify: `crates/industry/src/millwright.rs:60-146` (token from the app; `me` = `Gh::login()`; delete the `me != b.login` and `bot == me` refusals; `bot = me`)
- Modify: `crates/millwright/src/facts.rs:202,212,261,268,284,309-310`, `crates/millwright/src/run.rs:66,166`, `crates/millwright/src/marker.rs`
- Modify: `crates/industry/src/host/units.rs:60-64` (the service no longer loads every factory layer), `industry-millwright.service`
- Test: `crates/millwright` tests, `crates/industry` millwright tests

**Interfaces:**
- Consumes: Task 1 (curl `mint` with `Scope::agents`, `login_answer`).
- Produces: `marker::is_millwrights(body: &str) -> bool` (any `<!-- tehas:millwright ` marker). In `facts.rs`, "mine" = author is the app AND `is_millwrights(body)`; "the factory's" = author is the app AND NOT `is_millwrights(body)`; "someone else" = author is not the app. A `tehas:ready` labelled by the app counts as mine (cycles cannot label; the dispatcher does not set `tehas:ready` — verify with `rg -n 'tehas:ready' ~/work/tehas/console --type rust` against the release tag, and if the dispatcher does set it, stop and raise it).

- [ ] **Step 1: Failing tests:** `one_login_split_by_marker` (same author, one comment with a marker, one without → mine / factory's); `others_are_others`; `ready_by_the_app_counts`; `millwright_runs_when_bot_is_me` (no refusal); `millwright_token_is_scoped`.
- [ ] **Step 2: Run** `cargo test -p millwright -p industry millwright` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `Millwright: acts as the industry's app, knows its comments by marker`.

### Task 6: Delete the dead identities

**Files:**
- Modify: `crates/concierge/` (remove key reading/validation), `crates/front/src/secrets.rs:1-19,113-127`
- Modify: `crates/settings/src/lib.rs` (delete the `[foreman]` → `[workshop]` alias reader beyond the Task 2 warning, `INDUSTRY_HOST_APP_*` mentions)
- Modify: `docs/specs/2026-11-01-skills-evolve.md` (the planned host app becomes "the industry's app, scoped"), `docs/specs/2026-10-30-concierge.md`, `docs/specs/2026-10-29-millwright-chat.md` (a dated note at the top: superseded by the one-app spec)

- [ ] **Step 1:** `rg -n 'CONCIERGE_APP_KEY|OAUTH_CLIENT_SECRET|FOREMAN|HOST_APP|MILLWRIGHT_TOKEN|WORKSHOP_APP_KEY' crates deploy docs` — every remaining hit is the Task 2 warning list or a superseded note.
- [ ] **Step 2: Run** `cargo test --workspace && cargo clippy --workspace -- -D warnings` — PASS.
- [ ] **Step 3: Commit** `Remove the concierge, front and host app identities`.

### Task 7: `industry github` wizard

**Files:**
- Create: `crates/industry/src/host/github_setup.rs`
- Modify: `crates/industry/src/host/settings_phase.rs:371-460` (`secrets`: ask only `GITHUB_APP_KEY` when `[github]` is set; otherwise run the wizard), the CLI command table (`industry github setup|check`)
- Test: `crates/industry/tests/github_setup.rs`

**Interfaces:**
- Consumes: Task 1 lookups; the init's existing settings-repo PR path for writing `[github] app_id`.
- Produces: `industry github setup [--existing --app-id N --app-key-file P] [--owner O] [--name N]` and `industry github check`. Same manifest, data-link hand-off, code parsing, conversion and polling as tehas plan Task 7 (separate code: the repos share none). Default name `<owner>-industry`. Manifest `callback_urls` = `https://chat.<domain>/auth/callback` (use the workshop's existing callback path; read it from `crates/workshop/src/github.rs` sign-in) when `[workshop]` has a domain, else empty and a printed note. Writes `INDUSTRY_GITHUB_APP_KEY`, `INDUSTRY_GITHUB_CLIENT_ID`, `INDUSTRY_GITHUB_CLIENT_SECRET` straight into the credstore layer `industry.env`.
- Reach check: every factory `TEHAS_REPO` and set `TEHAS_*_REPO`, backlogs, the settings repo, `tehas-app/tehas` and `tehas-app/tehas-industry` release repos; per repo `ok` or `missing — install: https://github.com/apps/<slug>/installations/new`.

- [ ] **Step 1: Failing tests:** `manifest_matches_tehas_permissions` (same seven, no hook, no events); `conversion_stores_three_secrets_never_prints_them` (fake API; stdout and the Debug of every value hold no `BEGIN` and no secret); `poll_finds_installation` (fake answers `[]` twice then one installation); `check_lists_missing_repos_with_link`; `rerun_on_configured_host_does_not_create` (with `[github]` set and the key present → no manifest step, check only); `init_runs_the_wizard_when_github_is_absent`.
- [ ] **Step 2: Run** `cargo test -p industry --test github_setup` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS; the headless Chrome check as in the tehas plan, recorded in the PR.
- [ ] **Step 5: Commit** `industry github: make or take the industry's app`.

### Task 8: Docs

**Files:**
- Modify: `deploy/README.md:432-478,641-643,1187-1190` (one app; `industry github setup`; the permissions table; drop per-factory app text)
- Modify: `AGENTS.md`/`CLAUDE.md` mentions of separate millwright or workshop apps, if any (`rg -n 'millwright.*app|workshop app' AGENTS.md CLAUDE.md docs/handover`)

- [ ] **Step 1:** update; **Step 2:** docs build/lint as the repo runs it in CI; **Step 3: Commit** `Docs: one GitHub App per industry`.

---

## Release pair A

- [ ] tehas plan Tasks 1–8 merged; industry Tasks 1–8 merged.
- [ ] Both released together; industry's release notes list the warnings and refusals.

## Migration (operator, after pair A)

The first industry (its existing app):
- [ ] On the app's settings page: generate a client secret (the one manual step); `industry github setup --existing --app-id 5452597 --app-key-file <pem>` stores key, client ID and secret.
- [ ] Settings repo PR: add `[github] app_id = 5452597`; delete the obsolete fields from `industry.toml` and every `factories/*/instance.env`.
- [ ] Drain: wait for running cycles to end (`sudo -u industry industry status --state /var/lib/industry/state/loop` shows none running), or let them finish under the old settings.
- [ ] `sudo systemctl start industry-pull`, `sudo industry factory create <f>` for tehas-tehas, tehas-industry, tehas-lab; recreate the workshop.
- [ ] `industry github check` all `ok`; one cycle opens a PR as `tehas-app-bot[bot]`; one chat millwright action shows as `tehas-app-bot[bot]`.
- [ ] Uninstall and delete `tehas-app-millwright`.

The second industry (its own app):
- [ ] Same steps; `[foreman]` removed. Ask the owner before deleting its separate millwright app.

## Release pair B (after both migrations)

- [ ] tehas: the three obsolete names refused instead of warned (Task 1 test flips: `obsolete_app_settings_are_refused`).
- [ ] industry: every Task 2 warning becomes a refusal; delete `settings::obsolete` and the old-name key fallback.
- [ ] Release together.
