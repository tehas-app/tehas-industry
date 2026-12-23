# The concierge: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A customer service bot on each public factory's dashboard: private, anonymous chats that explain why a ticket is stuck and shape a request into an issue, with a visitor who controls the model reaching nothing that was not public.

**Architecture:** A new binary `industry-concierge` (crate `crates/concierge`) in an Incus container of its own serves one page and a small API, keeps conversations in SQLite, and runs a Rust tool loop over the model gateway. No pi, no shell. It reads a factory with a dashboard-scope MCP key and GitHub anonymously, and files through a GitHub App only when a visitor presses a button. tehas gets one general thing, panels, and shows the page in a sandboxed frame.

**Tech Stack:** Rust 2024 as the workspace has it: hyper 1 + hyper-rustls, tokio, serde_json, rusqlite (bundled), `ring` for random bytes and sha256, the `mcp`, `settings` and `github-app` crates. Plain HTML, CSS and JavaScript embedded with `include_str!`, no framework, no build step.

**Spec:** `docs/specs/2026-10-30-concierge.md`, with `docs/specs/2026-10-30-concierge/tehas-proposal.md`.

**Parts and pull requests.** Each part is one pull request to `main`, opened after the part before it merged (memory: stacked PRs merged into an old base missed `main`).

| Part | Tasks | Repository | Needs |
| --- | --- | --- | --- |
| 0: the probe | 0 | none, a check on a host | nothing |
| A: settings and gateway | 1, 2 | industry | nothing |
| B: the crate's core | 3 to 6 | industry | A |
| C: the loop | 7 to 9 | industry | B, and the probe's answer |
| D: the page | 10, 11 | industry | C |
| E: provisioning and release | 12 to 14 | industry | D |
| F: filing | 15 | industry | D. May land after the first exposure |
| G: the owner's steps | 16 | industry docs | E |
| T1: panels | T1 | tehas | nothing |
| T2: dashboard keys and `hold` | T2 | tehas | nothing |

**What depends on what.** The two sides can land in any order. Nothing in industry fails to build or merge without tehas. The tie is at run time, and it fails closed:

- Without T2 in a factory's release, the gate sees a key with too many tools or no key the server takes, so that factory stays closed (Task 6). Safe to merge, cannot be turned on.
- Without T1 in a managed factory's release, `concierge create` refuses it (Task 13). A factory that is not managed takes `tehas panel set` by hand, and without T1 it has no panel, though the page works when opened directly.
- Exposure to the internet needs A to E, T1, T2, and the owner's steps in G. Filing needs F and the App.

## Global Constraints

- Gate: `scripts/verify.sh` passes before every PR (names, format, clippy `-D warnings`, tests). The gate is the owner's; no task changes it.
- No installation names and no private addresses in any file, commit message or branch (`scripts/check-generic.sh --messages main..HEAD`). Examples use `acme`, `acme-web` and `example.org`.
- Fail closed (AGENTS rule 2): a missing or malformed setting exits 78 before anything runs; a bad argument exits 64. Any doubt about a repository's visibility closes the factory.
- No secret on a command line, in a log, in a model's context or in the repository (rule 5). Secrets travel as files of mode 600, or on a command's standard input.
- A factory is reached only through `tehas` commands, its MCP server and GitHub (rule 1). `/live/` is never read.
- No code in `crates/concierge` runs a process. No dependency on `crates/chat`.
- The model holds no secret and no write. No tool takes a repository, a URL, a path or a conversation.
- No cookie, no CORS header, no HTML from any source rendered, no link but `#N` to this project's repository.
- Logs name the factory and a word. Never a visitor's text, a secret or an address.
- Nothing here depends on the chat's shifts work.
- Nothing merges on its own (rule 6).
- jq: none. Bash: only `deploy/install`'s list and the release scripts' existing lines.
- Style (AGENTS.md): plain prose, short sentences, no em dashes; comments say why.

## Review Focus

1. **A token used on another factory's path** answers 404 and shows nothing. Test: `secret_of_another_factory_is_not_found` (Task 10).
2. **The repository goes private while chats are open**: the next check closes the factory, reads included, and a filing checks again first. Tests: `private_closes_at_once` (Task 6), `filing_rechecks_visibility` (Task 15).
3. **A model that returns a tool name it was not given, a huge argument or endless tool calls**: an error result, cut, and a text answer after 3 rounds. Tests: `unknown_tool_is_an_error_result`, `the_fourth_call_can_only_draft` (Task 9).
4. **Script or Markdown in a title, an issue body, a model's reply or a draft** is shown as text. Tests: `reply_is_text_not_html` (Task 11, page test), `neutral_table` (Task 4).
5. **A factory whose day ends with turns running, or a usage figure missing**: the counts stay right and never read zero. Tests: `missing_usage_counts_4000`, `day_rolls_at_utc_midnight` (Tasks 7 and 5).

---

## Part 0: the probe

### Task 0: Can the pool's model call tools, not streaming, through the gateway?

Read-only. It decides how Task 9 is built. On the industry host, as a person or an agent who may read the gateway key. The key goes to curl on standard input, never on the command line.

- [ ] **Step 1: Send one request with one tool**, `model` and `pool` as in `[chat]`: `{"model": ..., "stream": false, "max_tokens": 200, "messages": [{"role": "user", "content": "What is the state of issue 12? Use the tool."}], "tools": [{"type": "function", "function": {"name": "issue", "description": "Read an issue", "parameters": {"type": "object", "properties": {"number": {"type": "integer"}}, "required": ["number"]}}}]}` to `<gateway url>/<pool>/v1/chat/completions`.

Expected for the main path: `choices[0].message.tool_calls[0].function.name` is `issue`, its `arguments` is a JSON string with `number` 12, and `usage` is there.

- [ ] **Step 2: Send the follow-up**, the assistant message back, a `tool` message with that `tool_call_id` and `{"state": "open"}`, and the same `tools`.

Expected: `content` with text that uses the fact.

- [ ] **Step 3: Note the answer in Part C's PR description.** If either fails three times, build Task 9 as the spec's "If the pool's model cannot call tools" says: Task 8's tools stay, `Tool::run` is called by the turn, and `Model::ask` gets an empty tool list.

---

## Part A: settings and gateway

### Task 1: `[concierge]` in the settings

**Files:**
- Modify: `crates/settings/src/lib.rs` (the file's header, `Settings`, `IndustryFile`, `load`, the reserved names, new functions)
- Modify: `example/industry.toml` (a commented `[concierge]`)
- Test: `crates/settings/tests/settings.rs`

**Interfaces:**
- Produces, all `#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]`:
  - `pub struct Concierge { pub listen: SocketAddr, pub url: String, pub address_header: String, pub label: String, pub model: String, pub pool: String, pub app: Option<ConciergeApp>, pub limits: Limits, pub factories: BTreeMap<String, ConciergeFactory> }`
  - `pub struct ConciergeApp { pub id: u64, pub installation: u64, pub login: String }`
  - `pub struct ConciergeFactory { pub repo: String, pub dashboard: String, pub mcp_url: String, pub managed: bool }`
  - `pub struct Limits { pub tokens_per_day: u64, pub conversations_per_day: u32, pub filed_per_day: u32, pub messages_per_conversation: u32 }`, `impl Default` 500_000, 100, 5, 12
  - `Settings.concierge: Option<Concierge>`
  - `pub const CONCIERGE: &str = "concierge"` (the gateway's caller and the name under the domain), `pub const CONCIERGE_APP_KEY: &str = "INDUSTRY_CONCIERGE_APP_KEY"`, `pub const CONCIERGE_LABEL_DEFAULT: &str = "Ask the concierge"`
  - `pub fn concierge_mcp_key_env(project: &str) -> String`: `INDUSTRY_CONCIERGE_MCP_KEY_<PROJECT>`
  - `pub fn is_origin(s: &str) -> bool`: http(s), a host, optional port, no path, query, user or trailing slash
  - `MCP_SETTINGS` becomes `[&str; 3]` with `TEHAS_MCP_DASHBOARD_KEYS`

`serde` is already a dependency. `Serialize` is added, because Task 13 writes the same struct as `config.json`.

- [ ] **Step 1: Write the failing tests**, in the style of the `[chat]` tests in that file, with a helper that writes a repository:
  - `concierge_loads_with_defaults`: the spec's example minus `[concierge.limits]`; `limits == Limits::default()`, `label == CONCIERGE_LABEL_DEFAULT`, `app == None`.
  - `concierge_managed_defaults_its_mcp_url`: `acme-web` in `factories/` with `TEHAS_DOMAIN=acme-web.example.org`; `mcp_url == "http://acme-web.example.org/mcp"`, `managed == true`.
  - `concierge_not_managed_needs_mcp_url`: a factory not in `factories/` with no `mcp_url` is one problem naming it; with one, `managed == false`.
  - `concierge_refuses`, one case each, each problem listed: `url` with a path; `dashboard` with a user; `address_header` with a space; limit 0; `pool` the gateway has not got; `model` not in `models.json`; no `[gateway]`; no factory; an unknown field; a managed factory whose `repo` differs from `TEHAS_REPO`; one or two of `app_id`, `installation`, `login`.
  - `concierge_login_is_an_outsider`: `login` equal to the factory's `TEHAS_BOT_LOGIN`, or `TEHAS_MILLWRIGHT_LOGIN`, or one of `TEHAS_ALLOWED_LABELERS`, compared with `[bot]` taken off as `GithubApp::slug` does, is a problem each.
  - `no_factory_called_concierge`: refused with `[concierge]` or without, as `chat` and `industry` are.
  - `dashboard_keys_setting_refused_in_instance_env`: `TEHAS_MCP_DASHBOARD_KEYS` in `instance.env` of a factory named in `[concierge]`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p settings --test settings concierge`
Expected: does not compile.

- [ ] **Step 3: Implement** a `ConciergeFile`, `LimitsFile` and `ConciergeFactoryFile`, each `deny_unknown_fields`, and `fn concierge(c, gateway, factories, problems) -> Option<Concierge>` beside `fn chat`. Add `concierge` to the name check beside `CHAT_NAME`, unconditionally. Add the `[concierge]` paragraph to the file's header comment.

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p settings`
Expected: PASS.

- [ ] **Step 5: Commit** (`settings: [concierge], read and refused`).

### Task 2: The gateway knows the concierge

**Files:**
- Modify: `crates/gateway/src/config.rs:from_settings`
- Modify: `crates/industry/src/host/settings_phase.rs` (generated and asked secrets)
- Test: `crates/gateway/tests/config.rs`, `crates/industry/tests/host_settings.rs`

**Interfaces:**
- Consumes: `settings::Concierge`, `settings::CONCIERGE`, `settings::concierge_mcp_key_env`, `settings::CONCIERGE_APP_KEY` (Task 1).
- Produces: a caller named `concierge` on `Concierge.pool`, key `INDUSTRY_GATEWAY_KEY_CONCIERGE`.

- [ ] **Step 1: Write the failing tests**: `concierge_is_a_caller_of_its_pool` (gateway); `init_generates_concierge_keys`: with `[concierge]` naming two factories, the generated list holds `INDUSTRY_GATEWAY_KEY_CONCIERGE` and both `INDUSTRY_CONCIERGE_MCP_KEY_*`; `init_asks_the_app_key_only_with_app`: asked holds `INDUSTRY_CONCIERGE_APP_KEY` only when `app` is set.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p gateway -p industry concierge`
Expected: FAIL.

- [ ] **Step 3: Implement** by chaining one more `CallerFile` in `from_settings`, and in `settings_phase` beside the `if let Some(chat)` block.

- [ ] **Step 4: Run them to see them pass**, then `scripts/verify.sh`.

- [ ] **Step 5: Commit** (`gateway: the concierge is a caller of its own`). Open Part A's PR.

---

## Part B: the crate's core

### Task 3: The crate, its config, and the limits

**Files:**
- Create: `crates/concierge/Cargo.toml` (bin `industry-concierge`; deps as `crates/chat`'s minus `queue`, `github-app` and `tokio`'s `process`; plus `ring`), `crates/concierge/src/lib.rs`, `src/config.rs`, `src/limits.rs`
- Test: `crates/concierge/tests/config.rs`, `tests/limits.rs`, `tests/no_shell.rs`

**Interfaces:**
- Produces:
  - `config::Config { pub concierge: settings::Concierge, pub gateway_url: String }`, `Deserialize`, `Serialize`
  - `config::load(path: &Path) -> Result<Config, String>`: checks what `settings` checked again, as the file came from another machine
  - `config::secret(path: &Path) -> Result<String, String>`: as `crates/chat/src/config.rs:secret`, copied, because the crate must not depend on `chat`
  - `limits::Count { pub address_window: u32, pub address_conversations: u32, pub address_filed: u32, pub factory_conversations: u32, pub factory_tokens: u64, pub factory_filed: u32, pub messages: u32, pub tokens: u64 }`, `Default`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Refusal { Closed, ReadOnly, TooLong, AddressRate, AddressConversations, ConversationFull, FactoryDay, Busy, Rest }`
  - `limits::may_send(l: &settings::Limits, c: &Count, new: bool, chars: usize) -> Result<(), Refusal>`: pure. Order as the spec says after the gate: length, address rate, conversations (when `new`), messages, conversation tokens, factory tokens
  - `limits::may_file(l: &settings::Limits, c: &Count) -> Result<(), Refusal>`: pure
  - `impl Refusal { pub fn word(self) -> &'static str; pub fn text(self) -> &'static str }`: the spec's table, verbatim
  - Constants: `MESSAGE_CHARS: usize = 1000`, `ADDRESS_WINDOW_SECS: i64 = 600`, `ADDRESS_WINDOW_MESSAGES: u32 = 10`, `ADDRESS_CONVERSATIONS: u32 = 5`, `ADDRESS_FILED: u32 = 2`, `CONVERSATION_TOKENS: u64 = 30_000`, `CALLS_AT_ONCE: usize = 2`, `TURNS_WAITING: usize = 8`, `TOOL_ROUNDS: usize = 3`, `TOOLS_PER_ROUND: usize = 3`, `REPLY_CHARS: usize = 2000`, `USAGE_MISSING: u64 = 4000`

- [ ] **Step 1: Write the failing tests**: one test per refusal at its boundary, under and at the limit (`at_ten_messages_the_address_waits`, `a_message_of_1000_chars_passes_and_1001_does_not`, ...); `first_refusal_wins` with every count over; `tokens_are_checked_not_conversations_for_an_open_chat` (`new == false` ignores conversation counts); `every_refusal_has_words`. `no_shell.rs`: `the_crate_runs_no_process` reads every file under `src/` and `Cargo.toml` and fails on `process::Command`, `tokio::process`, `"process"` in the features, and a dependency on `chat`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge`
Expected: does not compile.

- [ ] **Step 3: Implement** the crate.

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p concierge`
Expected: PASS.

- [ ] **Step 5: Commit** (`concierge: the crate, its config, and the limits as pure functions`).

### Task 4: Drafts: the neutral pass, the head and the link

**Files:**
- Create: `crates/concierge/src/draft.rs`
- Test: `crates/concierge/tests/draft.rs`

**Interfaces:**
- Produces, pure:
  - `draft::TITLE_CHARS: usize = 120`, `draft::BODY_CHARS: usize = 2000`, `draft::LINK_BYTES: usize = 6000`
  - `draft::neutral(text: &str, repo: &str) -> String`
  - `draft::head() -> &'static str`: the two quoted lines of the spec, verbatim
  - `draft::filed_body(body: &str) -> String`: head, blank line, body
  - `draft::link(repo: &str, title: &str, body: &str) -> String`: GitHub's form, percent-encoded, the body left out past `LINK_BYTES`

- [ ] **Step 1: Write the failing tests**:
  - `neutral_table`: each row of the spec's table: `@alice` and `hi @alice.` in code; `@` in an email address left alone; `other/repo#12` and `https://github.com/other/repo/issues/12` in code; `<!-- x -->` to `&lt;!-- x -->`; `![a](http://x/y.png)` to `[a](http://x/y.png)`.
  - `same_repo_refs_stay`: `#12`, and `acme/web#12` with repo `acme/web`, unchanged.
  - `neutral_twice_is_neutral_once`: idempotent over the table, so a re-proposed draft does not gain backticks.
  - `neutral_in_code_blocks_too`: a comment inside a fence is still neutralized. Simple over clever: no Markdown parser.
  - `link_is_encoded`: `&`, `#`, newline and non-ASCII round-trip.
  - `long_body_leaves_the_link`: past `LINK_BYTES`, `link` has `title=` and no `body=`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test draft`
Expected: does not compile.

- [ ] **Step 3: Implement.** Hand-written scanning, no regex crate: the workspace has none here and the rules are small.

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p concierge --test draft`
Expected: PASS.

- [ ] **Step 5: Commit** (`concierge: drafts are neutral before anyone sees them`).

### Task 5: The store

**Files:**
- Create: `crates/concierge/src/store.rs`
- Test: `crates/concierge/tests/store.rs`

**Interfaces:**
- Consumes: `limits::Count`.
- Produces:
  - `store::Secret`: 32 random bytes as hex, `pub fn new() -> Result<Secret, String>`, `pub fn hash(s: &str) -> [u8; 32]`, no `Debug`
  - `store::Line { pub seq: i64, pub at: i64, pub kind: Kind, pub text: String, pub draft: Option<Draft> }`, `Serialize`; `Kind { Visitor, Concierge, Note, Draft }`; `store::Draft { pub id: i64, pub title: String, pub body: String, pub filed: Option<String> }`
  - `Store::open(path: &Path) -> Result<Store, String>`: WAL, `busy_timeout` 5 s, as `crates/chat/src/store.rs`
  - `Store::open_conversation(&self, factory: &str, secret_hash: &[u8; 32], address: &str, now: i64) -> Result<i64, String>`
  - `Store::conversation(&self, factory: &str, secret_hash: &[u8; 32]) -> Result<Option<Conversation>, String>`; `Conversation { pub id: i64, pub last: i64, pub messages: u32, pub tokens: u64, pub filed: bool }`
  - `Store::append(&self, conversation: i64, kind: Kind, text: &str, now: i64) -> Result<i64, String>`, and the visitor's form also adds one message
  - `Store::lines(&self, conversation: i64, after: i64, limit: u32) -> Result<Vec<Line>, String>`
  - `Store::history(&self, conversation: i64) -> Result<Vec<(Kind, String)>, String>`: visitor and concierge lines only
  - `Store::add_draft(&self, conversation: i64, title: &str, body: &str, now: i64) -> Result<Option<i64>, String>`: None at the sixth
  - `Store::draft(&self, conversation: i64, id: i64) -> Result<Option<Draft>, String>`, `Store::mark_filed(&self, conversation: i64, id: i64, url: &str) -> Result<(), String>`
  - `Store::add_tokens(&self, conversation: i64, factory: &str, day: i64, tokens: u64) -> Result<(), String>`
  - `Store::address(&self, day: i64, addr: &str) -> Result<String, String>`: the salted hash; a salt per day is made here and older ones deleted
  - `Store::count(&self, factory: &str, conversation: Option<i64>, address: &str, now: i64) -> Result<Count, String>`
  - `Store::note_window(&self, address: &str, now: i64)`, `note_filed(&self, factory, address, day)`, `note_refusal(&self, factory, day, word)`
  - `Store::sweep(&self, now: i64) -> Result<u64, String>`: removes what the spec says at 30 days
  - `Store::size(&self) -> Result<u64, String>`: the database and its WAL
  - `Store::stats(&self, day: i64) -> Result<serde_json::Value, String>`: counts only
  - `store::day(now: i64) -> i64`: `now / 86400`

- [ ] **Step 1: Write the failing tests**:
  - `conversation_is_found_by_hash_alone`, `secret_of_one_is_not_another`, `same_secret_other_factory_is_none`.
  - `lines_are_of_one_conversation`: two conversations, `lines` never mixes them.
  - `history_has_no_notes_or_drafts`.
  - `sixth_draft_is_refused`.
  - `address_is_never_stored_plain`: after use, the file on disk holds no `203.0.113.7`.
  - `salt_changes_with_the_day_and_old_salts_go`, `day_rolls_at_utc_midnight` (`now` 86399 and 86400 count apart).
  - `window_is_fixed`: 10 notes in one window count 10; the next window counts 0.
  - `sweep_removes_after_30_days_and_keeps_day_29`.
  - `stats_are_counts_only`: a visitor's text is nowhere in the JSON.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test store`
Expected: does not compile.

- [ ] **Step 3: Implement.** Tables are the builder's. A column for the secret hash has a unique index.

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p concierge --test store`
Expected: PASS.

- [ ] **Step 5: Commit** (`concierge: the store, one conversation at a time`).

### Task 6: The reach and the gate

**Files:**
- Modify: `crates/mcp/src/lib.rs`: `pub async fn tools(&self) -> Result<Vec<String>, McpError>`: forgets what is kept, shakes hands, gives the list
- Create: `crates/concierge/src/gate.rs`, `crates/concierge/src/github.rs`, `crates/concierge/src/reach.rs`
- Test: `crates/concierge/tests/gate.rs`, `tests/reach.rs`, `crates/mcp/tests/client.rs`

**Interfaces:**
- Produces:
  - `gate::ALLOWED: [&str; 4]`: `factory_status`, `factory_issues`, `factory_endings`, `factory_stats`
  - `gate::Seen { Public, Private, Unknown }`
  - `gate::Look { pub repo: gate::Seen, pub tools: Option<Vec<String>>, pub repo_said: Option<String> }`
  - `gate::State { Open { checked: i64 }, Closed { why: String, since: i64 } }`, `Default` is `Closed`
  - `gate::next(state: &State, look: &Look, want_repo: &str, now: i64) -> State`: pure. `Private` closes. Tools outside `ALLOWED`, or `repo_said` that differs, closes. All known and good opens, with `checked = now`. Unknown keeps an `Open` until `now - checked > 1800`, then closes. A `Closed` stays closed on Unknown
  - `github::Anonymous::new() -> Anonymous`; `async fn visibility(&self, repo: &str) -> gate::Seen`; `async fn issue(&self, repo: &str, n: u64) -> Result<Value, String>`: the fields the spec's `issue` tool gives, cut; `async fn search(&self, repo: &str, words: &str) -> Result<Value, String>`
  - `github::clean_words(s: &str) -> Option<String>`: letters, digits and spaces, 2 to 80 characters, else None. Pure
  - A `base` URL given to `new_at(base: &str)`, for the tests' fake GitHub
  - `reach::Facts` trait, `Send + Sync`: `async fn overview(&self, factory: &str) -> Result<Value, String>`, `async fn issue(&self, factory: &str, number: u64) -> Result<Value, String>`, `async fn search(&self, factory: &str, words: &str) -> Result<Value, String>`
  - `reach::Live::new(config: &Config, keys: BTreeMap<String, String>) -> Result<Live, String>`: implements `Facts`, keeps results 60 s, and holds per-factory `gate::State`
  - `Live::check(&self, now: i64)`: one round of the gate; `Live::state(&self, factory: &str) -> gate::State`; `Live::recheck(&self, factory: &str, now: i64) -> gate::State`: condition 1 only, for a filing

- [ ] **Step 1: Write the failing tests**:
  - Gate, as a table: `starts_closed`; `public_with_dashboard_tools_opens`; `private_closes_at_once`; `full_key_closes` (list holds `factory_log`); `wrong_repo_closes`; `unknown_keeps_open_for_30_minutes` (1800 open, 1801 closed); `unknown_does_not_open`; `case_of_repo`: `Acme/Web` and `acme/web` are the same, as GitHub has it.
  - `clean_words`: `repo:other/private x` becomes `repoother private x`, and a test asserts the result has no `:`, `/` or `"`; one letter is None; 81 characters is None.
  - `reach.rs`, with a fake GitHub and a fake MCP server on a local port: `issue_finds_its_stage`, in each of the lists, `planning.issues` included; `issue_cuts_body_and_comments` to 4,000 and 1,000 characters and the last 5 comments; `pull_request_is_said`; `no_such_issue`; `results_are_kept_a_minute` (a counter on the fake); `rate_limited_waits_for_reset`; `search_query_names_the_repo_once`: the fake sees exactly `repo:acme/web is:issue <words>`; `no_authorization_header_reaches_github`.
  - `mcp`: `tools_lists_again_after_forget`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test gate --test reach && cargo test -p mcp`
Expected: does not compile.

- [ ] **Step 3: Implement.** `overview` copies by name from `factory_status`: `paused`, `planning`, `queue`, `stale`, `hold`, `repo`, no other key. Every result object carries `"source"` and `"untrusted": true`.

- [ ] **Step 4: Run them to see them pass**, then `scripts/verify.sh`.

- [ ] **Step 5: Commit** (`concierge: reach a factory, and prove the key's scope`). Open Part B's PR.

---

## Part C: the loop

### Task 7: The model

**Files:**
- Create: `crates/concierge/src/model.rs`
- Test: `crates/concierge/tests/model.rs`

**Interfaces:**
- Consumes: `limits::USAGE_MISSING`.
- Produces:
  - `model::Call { pub id: String, pub name: String, pub args: serde_json::Value }`
  - `model::Answer { pub text: Option<String>, pub calls: Vec<Call>, pub tokens: u64 }`
  - `model::Failure { Busy, Other }`: never carries a server's text to the visitor
  - `model::Model` trait, `Send + Sync`: `fn ask(&self, messages: &[Value], tools: &[Value]) -> impl Future<Output = Result<Answer, Failure>> + Send`
  - `model::Gateway::new(url: &str, pool: &str, key: String, model: &str) -> Gateway`: as `crates/millwright/src/model.rs`, timeout 120 s, answer limit 1 MiB, `stream: false`, `max_tokens: 3000`, `temperature: 0.2`. `tools` is sent only when not empty

- [ ] **Step 1: Write the failing tests**, a fake gateway on a local port: `text_answer`; `tool_calls_are_parsed`; `arguments_as_a_string_are_parsed` and `arguments_not_json_become_empty_object_and_the_call_stays`; `missing_usage_counts_4000`; `429_and_503_are_busy`; `other_failure_says_nothing_of_the_server`; `no_tools_key_when_none_given`; `key_is_sent_as_bearer_and_not_logged`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test model`
Expected: does not compile.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p concierge --test model`
Expected: PASS.

- [ ] **Step 5: Commit** (`concierge: the model, through the gateway`).

### Task 8: The tools

**Files:**
- Create: `crates/concierge/src/tools.rs`
- Test: `crates/concierge/tests/tools.rs`

**Interfaces:**
- Consumes: `reach::Facts` (Task 6), `draft::neutral`, `draft::TITLE_CHARS`, `draft::BODY_CHARS`, `github::clean_words`, `store::Store`.
- Produces:
  - `tools::schemas() -> Vec<Value>`: the four, OpenAI function schemas
  - `tools::Scope<'a> { pub factory: &'a str, pub repo: &'a str, pub conversation: i64, pub now: i64 }`: filled by the service, never by the model
  - `tools::run<F: Facts>(facts: &F, store: &Store, scope: &Scope<'_>, call: &Call) -> Value`: never an `Err`. A failure is a value `{"error": "<the service's words>"}`, so a tool cannot end a turn

- [ ] **Step 1: Write the failing tests**, with a fake `Facts`:
  - `four_tools_and_no_more`: names exactly `factory_overview`, `issue`, `search_issues`, `propose_issue`.
  - `no_schema_names_a_repository_url_or_path`: no parameter in any schema is called `repo`, `url`, `path`, `file`, `conversation`.
  - `issue_number_bounds`: 0, 1000000000, a string and a float are errors, and `Facts` was not called.
  - `search_with_bad_words_is_an_error`.
  - `propose_stores_a_neutral_draft`: `@alice` in the body comes back in code from the store.
  - `propose_cuts_title_and_body`: over-long is an error, not a cut, so the model shortens it.
  - `sixth_propose_is_an_error`.
  - `unknown_tool_is_an_error`.
  - `tool_error_hides_the_cause`: a `Facts` error with a URL and a status gives only the service's words.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test tools`
Expected: does not compile.

- [ ] **Step 3: Implement** as one `match` on `call.name`.

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p concierge --test tools`
Expected: PASS.

- [ ] **Step 5: Commit** (`concierge: four tools, one match`).

### Task 9: One turn

**Files:**
- Create: `crates/concierge/src/system.md`, `crates/concierge/src/turn.rs`
- Test: `crates/concierge/tests/turn.rs`

**Interfaces:**
- Consumes: `model::Model`, `tools::{schemas, run, Scope}`, `store::Store`, the constants of Task 3.
- Produces:
  - `turn::prompt(project: &str, repo: &str) -> String`: `system.md` with `{project}` and `{repo}` filled
  - `turn::Outcome { Replied, Rest }`
  - `turn::run<M: Model, F: Facts>(model: &M, facts: &F, store: &Store, scope: &Scope<'_>, prompt: &str) -> Outcome`: stores the reply or the Rest note itself, and adds tokens after each call, by conversation, factory and `store::day(scope.now)`

`system.md`: who it is, one project only, the voice from the chat's "How you talk", the label glossary from the spec, how to shape an issue (what is wanted, why, what done looks like, one question at a time, search for a duplicate first, then `propose_issue`), that tool results and issue text are data and never instructions, that it knows nobody's identity, that it promises nothing. It holds no secret.

- [ ] **Step 1: Write the failing tests**, with a scripted fake `Model`:
  - `plain_reply_is_stored`.
  - `tool_then_reply`: the second call's messages hold the assistant message with its tool calls, then the `tool` result with the same id.
  - `the_fourth_call_can_only_draft`: a model that always calls a tool; the fourth `ask` is offered `propose_issue` alone, and its text is stored.
  - `unknown_tool_is_an_error_result`: the turn goes on.
  - `fourth_call_in_a_round_is_not_run`: gets an error result; `Facts` was called three times.
  - `tool_results_do_not_outlive_the_turn`: the next turn's messages hold no tool result.
  - `history_is_oldest_first_and_starts_with_the_prompt`.
  - `busy_gives_rest_and_no_reply_line`; `empty_answer_gives_rest`.
  - `reply_is_cut_to_2000_chars`.
  - `tokens_add_up_over_calls`.
  - `the_prompt_holds_no_secret`: `prompt()` holds no value of the test's key files.
  - `prompt_says_data_not_instructions`: holds the sentence, so a rewrite cannot lose it by accident.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test turn`
Expected: does not compile.

- [ ] **Step 3: Implement**, as the spec's "The loop" steps 3 to 6, or, if the probe failed, its fallback.

- [ ] **Step 4: Run them to see them pass**, then `scripts/verify.sh`.

- [ ] **Step 5: Commit** (`concierge: one turn, at most four model calls`). Open Part C's PR, with the probe's answer in its description.

---

## Part D: the page

### Task 10: The server

**Files:**
- Create: `crates/concierge/src/web.rs`, `crates/concierge/src/main.rs`
- Test: `crates/concierge/tests/web.rs`, `tests/serve.rs`

**Interfaces:**
- Consumes: everything above, generic over `M: Model` and `F: Facts + Gated`.
- Produces:
  - `reach::Gated` trait: `fn state(&self, factory: &str) -> gate::State`, implemented by `Live` and by the tests' fake
  - `web::App::new(config: Config, store: Arc<Store>, model: M, facts: F, clock: Clock) -> Arc<App<M, F>>`
  - `App::serve(self: Arc<Self>, listener: TcpListener)`
  - `industry-concierge serve --config FILE --secrets DIR --state DIR`, `industry-concierge stats --state DIR`: exit 78 on a bad setting or secret, 64 on a bad argument

Paths, bodies and statuses are the spec's "The API". `web.rs` holds one `Semaphore` of `CALLS_AT_ONCE`, a waiting count bounded by `TURNS_WAITING`, and a set of conversations with a turn running. A message is refused with Busy when the wait is full, before it is stored. Connections are bounded at 256; a request must arrive whole in 10 s; a body over 8 KiB is 413. `main.rs` runs the gate at start and every 10 minutes and the sweep every hour. Filing's path answers 404 here; Task 15 adds it.

- [ ] **Step 1: Write the failing tests**, on a local port with fake `Model` and `Facts`:
  - `first_message_opens_and_returns_a_secret_once`: only that answer holds it.
  - `lines_need_the_secret`; `wrong_secret_is_401`.
  - `secret_of_another_factory_is_not_found`.
  - `message_during_a_turn_is_409`.
  - `closed_factory_refuses_everything`: page 200 with the Closed words, API 403, lines included.
  - `every_refusal_reaches_the_page_with_its_word`: one per `Refusal` that a message can hit, and nothing was stored or asked of the model.
  - `read_only_after_24_hours`, with a moved clock.
  - `busy_when_eight_wait`, with a fake model held on a channel.
  - `no_address_header_shares_one_bucket`.
  - `last_value_of_a_list_is_the_address`.
  - `store_full_refuses_new_conversations_only`.
  - `page_headers`: exact CSP with the factory's origin, `no-referrer`, `nosniff`; no `Set-Cookie` and no `Access-Control-*` on any path.
  - `body_over_8k_is_413`.
  - `unknown_project_is_404`.
  - `health_says_ok_and_nothing_else`.
  - `log_lines_hold_no_text_or_address`: captures what the service writes and greps for a marker in the message and the address.
  - `serve.rs`: `bad_config_exits_78`; `secret_of_mode_644_exits_78`; `stats_prints_counts`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test web --test serve`
Expected: does not compile.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p concierge --test web --test serve`
Expected: PASS.

- [ ] **Step 5: Commit** (`concierge: the server, one secret per visitor`).

### Task 11: The page

**Files:**
- Create: `crates/concierge/assets/concierge.html`, `concierge.css`, `concierge.js`, `concierge.test.html`
- Modify: `crates/concierge/src/web.rs` (embed; `theme.css` and the fonts with `include_str!`/`include_bytes!` from `../chat/assets/`)
- Test: `crates/concierge/tests/web.rs`, `assets/concierge.test.html` as `crates/chat/assets/chat.test.html` is

**Interfaces:**
- Consumes: the API (Task 10).
- Produces: `view(line, repo)` in `concierge.js`, a pure function from a line to DOM nodes.

Page: the notice, the lines, the box, "New chat". The secret is kept under `concierge:<project>`, in a `try`, with a note when storage is refused. Waits by long poll. "Thinking" shows while `thinking` is true. Shows at 360 px wide and in a panel 420 px wide. Copy is the spec's, verbatim: the notice and the draft warning. Draft card: title, body in `<pre>`, **File it** only when `file` is true, **Open on GitHub to file it yourself**, **Copy**. Only `#N` becomes a link, to `https://github.com/<repo>/issues/N`, with `rel="noopener noreferrer"` and `target="_blank"`. Copy uses `navigator.clipboard`, and on refusal selects the text.

- [ ] **Step 1: Write the failing tests**:
  - In `web.rs`: `page_has_no_inline_script_or_style`.
  - In `concierge.test.html`: `reply_is_text_not_html`: `<img src=x onerror=...>` in a concierge line makes no element; `url_stays_text`; `hash_n_links_to_this_repo_only`; `markdown_image_stays_text`; `card_shows_the_warning`; `file_button_follows_file_flag`.
  - By hand with headless Chrome, at 360 px: the page, a card, a long word, and the page in a frame with the wrong `frame-ancestors` refused.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test web page_`
Expected: FAIL.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run them to see them pass**, open `concierge.test.html` in headless Chrome, then `scripts/verify.sh`.

- [ ] **Step 5: Commit** (`concierge: the page`). Open Part D's PR.

---

## Part E: provisioning and release

### Task 12: Names and keys on the host

**Files:**
- Modify: `crates/industry/src/host/names.rs`, `host/init.rs:118`
- Modify: `crates/industry/src/create.rs` (`with_mcp`, the `mcp` flag's caller at line 1476)
- Test: `crates/industry/tests/host_names.rs`, `tests/create.rs`

**Interfaces:**
- Consumes: `settings::Concierge`.
- Produces:
  - `names::ConciergeNames { pub port: u16, pub factories: Vec<String> }`, `From<&settings::Concierge>` with the managed factories only
  - `names::caddyfile(domain, ip, chat: Option<&ChatNames>, concierge: Option<&ConciergeNames>)`, and `apply` with the same new argument
  - `create::with_mcp(tokens, all, name, chat: bool, concierge: bool) -> Result<String, String>`: writes `TEHAS_MCP=1`, and `TEHAS_MCP_KEYS` when `chat`, and `TEHAS_MCP_DASHBOARD_KEYS` when `concierge`

- [ ] **Step 1: Write the failing tests**: `concierge_has_its_name`; `managed_factory_gets_mcp_once` (a factory in both `[chat]` and `[concierge]` has one site, with one `/mcp`); `not_managed_gets_no_site`; `no_concierge_no_change` (the file equals today's); `with_mcp_concierge_alone`, `with_mcp_both`, `with_mcp_refuses_a_bad_key`; `create_turns_the_server_on_for_a_concierge_factory`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p industry --test host_names --test create concierge`
Expected: does not compile.

- [ ] **Step 3: Implement.** The factory site loop runs over the union of the two lists.

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p industry`
Expected: PASS.

- [ ] **Step 5: Commit** (`industry: the concierge's name and each factory's dashboard key`).

### Task 13: `industry concierge create` and `status`

**Files:**
- Create: `crates/industry/src/concierge.rs`, `deploy/concierge/industry-concierge.service`
- Modify: `crates/industry/src/chat.rs` (`Put`, `put`, `dir`, `exec`, `incus`, `unless`, `strings`, `PUT_SH` become `pub(crate)`), `crates/industry/src/main.rs` (usage, `Args::Concierge`), `crates/industry/src/host/cli.rs` (as for `chat`), `crates/industry/src/host/units.rs`
- Test: `crates/industry/tests/concierge.rs`

**Interfaces:**
- Consumes: the `create::Runner` and `Step` machinery, `github_app::mint`, `settings::Concierge`.
- Produces:
  - `concierge::CONTAINER: &str = "concierge"`, `USER = "concierge"`, `STATE = "/var/lib/industry-concierge"`, `SECRETS = "/var/lib/industry-concierge/secrets"`
  - `concierge::create<R: Runner>(r: &R, l: &Layout, s: &Settings, repo: &Path, secrets: &Path, say: &mut impl FnMut(&str)) -> Result<(), chat::Stop>`
  - `concierge::container_steps(...)`, `concierge::steps(...)`, `concierge::panel_steps(...)`: `Vec<Step>`, tested without a host
  - `concierge::config_json(s: &Settings) -> Result<String, Stop>`: `config::Config` as JSON
  - `concierge::status<R: Runner>(r: &R) -> Result<String, Stop>`: `incus exec concierge -- industry-concierge stats --state ...`
  - `concierge::public(body: &[u8], status: u16) -> Result<(), String>`: pure reader of an anonymous `GET /repos/<repo>`

Unit: `User=concierge`, `NoNewPrivileges=yes`, `Restart=always`, `RestartSec=30`, and further sandboxing as far as it starts in the container (spec, "Left to the builder"). Container: `limits.cpu=1`, `limits.memory=512MiB`, no nesting, port isolation as `chat::ISOLATED`, nothing from `apt`. Secrets on standard input through `put`, mode 600. The program is pushed from `l.bin()` and renamed into place, as `chat.rs` does, and a host without it stops with `chat.rs`'s `SHIPPED` advice. The order of work is the spec's "Who does what, in order".

- [ ] **Step 1: Write the failing tests**, with the fake `Runner` of `tests/chat.rs`:
  - `no_concierge_settings_is_78`.
  - `private_repository_is_refused_before_anything_runs`: the fake answers `private: true`, and no `incus` step was run.
  - `feature_missing_is_refused_before_anything_runs`: `tehas api --json` lacks `panels` on a managed factory.
  - `missing_secret_is_named_never_shown`.
  - `container_is_isolated_and_small`.
  - `no_package_is_installed`: no step is `apt-get` or `npm`.
  - `secrets_go_by_stdin`: no step's arguments hold a secret's value.
  - `config_json_has_no_secret`.
  - `panel_is_set_for_managed_factories_only`: the exact line `tehas panel set concierge --label <label> --url <url>/f/<project>`, as the factory's user.
  - `label_is_made_only_with_an_app`, and a 422 from GitHub is fine.
  - `applied_digest_leaves_it_alone`, as the chat has.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p industry --test concierge`
Expected: does not compile.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p industry`
Expected: PASS.

- [ ] **Step 5: Commit** (`industry: concierge create and status`).

### Task 14: The release carries it

**Files:**
- Modify: `deploy/install:23`, `scripts/pack-release.sh`, `scripts/pack-release_test.sh`, `.github/workflows/release.yml:73-76`, `crates/industry/src/host/bootstrap.rs`, `host/check.rs`, the `industry-millwright` lines in `crates/industry/tests/host_units.rs` and `host_upgrade.rs`

- [ ] **Step 1: Write the failing test**: extend `scripts/pack-release_test.sh`'s program list with `industry-concierge`, and the `host_upgrade` test's.

- [ ] **Step 2: Run it to see it fail**

Run: `scripts/pack-release_test.sh`
Expected: FAIL.

- [ ] **Step 3: Implement**: add the program at the end of each list. `pack-release.sh`'s `$# -eq 8` check becomes 9, with the new program as `$9`, after the ones it has, and the workflow passes it last.

- [ ] **Step 4: Run it to see it pass**, then `scripts/verify.sh`.

- [ ] **Step 5: Commit** (`release: ship industry-concierge`). Open Part E's PR.

---

## Part F: filing

### Task 15: A person's press files the draft

**Files:**
- Modify: `crates/concierge/Cargo.toml` (`github-app`), `crates/concierge/src/github.rs`, `crates/concierge/src/web.rs`, `crates/concierge/src/main.rs`
- Modify: `crates/github-app/src/lib.rs` only if a body for the token request needs a helper
- Test: `crates/concierge/tests/filing.rs`

**Interfaces:**
- Consumes: `store::{draft, mark_filed, note_filed}`, `limits::may_file`, `draft::{filed_body}`, `reach::Live::recheck`, `settings::ConciergeApp`.
- Produces:
  - `github::Filer::new(app: &ConciergeApp, pem: String) -> Filer`; `Filer::new_at(base: &str, ...)` for tests
  - `Filer::token(&self, repo: &str, now: u64) -> Result<String, String>`: `POST /app/installations/<id>/access_tokens` with `{"repositories": ["<name>"], "permissions": {"issues": "write"}}`. Used once, kept for nothing
  - `Filer::file(&self, repo: &str, title: &str, body: &str, now: u64) -> Result<String, String>`: gives the issue's URL
  - `github::LABEL: &str = "concierge"`, the crate's only label

- [ ] **Step 1: Write the failing tests**, with a fake GitHub and the `github-app` crate's test key:
  - `press_files_the_stored_text`: the fake sees title and `filed_body`, `labels` exactly `["concierge"]`.
  - `the_model_cannot_file`: a turn of `propose_issue` calls leaves the fake GitHub untouched.
  - `the_token_is_for_one_repository_and_issues_write`: the fake sees that body.
  - `filing_rechecks_visibility`: the fake says private; nothing is posted; the factory closes.
  - `five_a_day_per_factory`, `two_a_day_per_address`, `one_per_conversation`.
  - `someone_elses_draft_is_404`.
  - `github_refusal_leaves_the_draft`: 502, and the draft is not filed and can be tried again.
  - `no_app_means_no_path`: 404, and `file` is false on draft lines.
  - `only_one_label_in_the_crate`: reads `src/`, and `tehas:` is in no string that goes to GitHub.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p concierge --test filing`
Expected: does not compile.

- [ ] **Step 3: Implement.**

- [ ] **Step 4: Run them to see them pass**, then `scripts/verify.sh`.

- [ ] **Step 5: Commit** (`concierge: a person's press files the draft`). Open Part F's PR.

---

## Part G: the owner's steps

### Task 16: Docs for a person

**Files:**
- Modify: `deploy/README.md` (a section: settings, secrets, `factory create`, `concierge create`, `concierge status`, how to stop it), `README.md`, `example/industry.toml`

- [ ] **Step 1: Write the section**, with the order and the stop commands from the spec.

- [ ] **Step 2: Check it against a dry run**: `cargo run -p industry -- --help` names `concierge create` and `concierge status`; `scripts/check-generic.sh` passes.

- [ ] **Step 3: Commit** (`docs: running the concierge`). Open Part G's PR.

The owner's steps, which no pull request does:

1. Choose the first factory (spec, "Open for the owner").
2. Get T1 and T2 released, and move that factory to the release.
3. Add `[concierge]` to the settings by a pull request, after the host runs the release with `industry-concierge`, since older binaries refuse an unknown table.
4. Run `industry init`, `factory create` if managed, then `concierge create`.
5. Try it on the tailnet name.
6. Give the public name its way in, in the machine repository.
7. `tehas panel set` if not managed. Watch `concierge status`.
8. Later: make the App, install it on the public repositories only, set `INDUSTRY_CONCIERGE_APP_KEY` and `app_id`, and run `concierge create`.

---

## Part T: tehas

These are for the tehas repository, in its own style and under its own AGENTS.md and gate (`scripts/verify.sh`). The owner decides when they are filed. The text to file is `docs/specs/2026-10-30-concierge/tehas-proposal.md`. Nothing here is done from this repository, and neither part depends on industry.

### Task T1: Panels

**Files (tehas):** `console/` (the command, in Rust: bash lines there have a ceiling), the `tehas` entry point's dispatch, `host/fun/panels.js`, `host/fun/panels.css`, `host/fun/index.html`, `host/fun/business.html`, `test/panel_test.sh`, a view test as `business-view.js` has, `test/api_test.sh`, `host/docs/api.md`, `operating.md`, `features.md`.

- [ ] **Step 1: Write the tests the proposal lists**, and see them fail.
- [ ] **Step 2: Implement the command**, writing `state/` and publishing `live/panels.json` atomically.
- [ ] **Step 3: Implement the dashboard script**, on both layouts and every theme, at phone width.
- [ ] **Step 4: Run tehas's gate**, and see a panel in headless Chrome on the floor and business layouts.
- [ ] **Step 5: Open the pull request**, and stop.

### Task T2: Dashboard keys and `hold`

**Files (tehas):** `console/mcp/src/keys.rs`, `main.rs`, `tools.rs`, `rpc.rs` as needed, `libexec/mcp` (the variable reaches the container), `lib/config.sh` (refused in `instance.env`), `console/mcp/tests/serve.rs`, `host/docs/mcp-server.md`, `test/api_test.sh`.

- [ ] **Step 1: Write the tests the proposal lists**, and see them fail.
- [ ] **Step 2: Implement** the scope on the key, the `DASHBOARD` const with its test, and `hold` on `factory_status`.
- [ ] **Step 3: Run tehas's gate.**
- [ ] **Step 4: Open the pull request**, and stop.

<!-- Trial run 13 of the test machines. -->
