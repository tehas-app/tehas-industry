# Millwright chat: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An always-on millwright per factory, in a container on the industry host, behind `chat.<domain>`: a chat on the left, a draggable priority queue on the right, a tab per factory, and a landing page at `industry.<domain>`.

**Architecture:** A new binary `industry-chat` (crate `crates/chat`) runs one `pi --mode rpc` process per factory with the millwright skills, sets the pace (watch, pass, the administrator's messages), keeps transcripts and the queue in SQLite, serves the pages, and keeps `tehas:next` on what a pure queue rule (crate `crates/queue`) picks. It reads factories through their read-only MCP servers (crate `crates/mcp`, binary `industry-mcp`, also used by the skill's adapter) and changes them only through `industry millwright-gate`, a forced SSH command on the host that allows status, drain and undrain. `industry chat create` makes the container.

**Tech Stack:** Rust 2024 as the workspace has it: hyper 1 + hyper-rustls, tokio, serde_json, rusqlite (bundled), the `github-app` crate for the App's JWT. Plain HTML, CSS and JavaScript for the pages, embedded with `include_str!`, no framework, no build step. pi with pi-rukas. Bash only where the skill already is bash.

**Spec:** `docs/specs/2026-10-29-millwright-chat.md`, with its mockup `docs/specs/2026-10-29-millwright-chat/mockup.html`.

**Parts and pull requests:** Part A (tasks 1 to 2), Part B (3 to 4), Part C (5 to 6), Part D (7 to 13), Part E (14), Part F (15). Each part is one pull request to `main`, opened after the previous one merged (memory: stacked PRs merged into an old base missed `main`). Part F is text for other repositories and the owner's steps.

## Global Constraints

- Gate: `scripts/verify.sh` passes before every PR (names, format, clippy `-D warnings`, tests). The gate is the owner's; no task changes it. Add `skills/millwright/scripts/test.sh` cases where a task changes the skill's scripts, and run it by hand.
- No installation names and no private addresses in any file, commit message or branch (`scripts/check-generic.sh --messages main..HEAD`). Examples use `acme`, `acme-web` and the documentation ranges (192.0.2.0/24).
- Fail closed (AGENTS rule 2): a missing or malformed setting exits 78 before anything runs; a bad argument exits 64. New codes: 77 a gate refusal, 69 an MCP tool the factory does not have.
- No secret on a command line, in a log, in a transcript line shown on the page, or in the repository (rule 5). Secrets travel as files of mode 600 or in a child's environment.
- Never stop a running cycle (rule 3). Nothing here calls stop, destroy or upgrade.
- Nothing merges on its own (rule 6). Millwright never merges; this plan's PRs are opened and left.
- tehas is reached only through its MCP server and `tehas` commands run by industry (rule 1). No file of a factory is read.
- Millwright never develops: the App has no Contents write on a factory's repository, and the system prompt forbids code, commits and builds.
- The queue only sorts: the only label it sets or clears is `tehas:next`.
- jq: no new jq program; logic goes in Rust. What jq the skill keeps must run on jq 1.7.
- Style (AGENTS.md): plain prose, short sentences, no em dashes; comments say why.
- The look is beesknees26: tokens copied from tehas `host/fun/theme-beesknees26.css` with a comment naming the tehas commit, IBM Plex woff2 files and `IBMPlex-OFL.txt` copied beside them.

## Review Focus

1. **The factory's status cannot be read** (MCP down, 401, timeout): no label is added or removed, and the tab says the queue is paused and why. Test: `unreadable_status_changes_no_labels` (Task 10).
2. **A `tehas:next` a person set by hand** on an issue the rule did not pick is removed like any other, and the chat says so once ("I took tehas:next off #6: the queue puts #2 first"), so the person sees why. Owner decision, 2026-10-29: millwright manages every `tehas:next`. Test: `labels_remove_every_unwanted_next` (Task 1), `sync_notes_removed_label` (Task 10).
3. **A reserved issue** (`MW_RESERVED`, or in review) dragged into Priority is shown as reserved and never marked. Test: `reserved_is_never_picked` (Task 1).
4. **The administrator types while a turn runs, or while pi is restarting**: the message is sent as a steer, or kept and sent first when pi is back; never dropped. Tests: `admin_during_turn_is_a_steer`, `admin_while_down_waits_for_up` (Task 8).
5. **An issue title or comment with HTML or script** is shown as text, in the chat and in the queue. Test: `titles_are_text_not_html` (Task 13, in the page's JS test, and `escape` in Rust for the landing page).

---

## Part A: the queue rule (crate `crates/queue`)

### Task 1: What starts next, and which labels change

**Files:**
- Create: `crates/queue/Cargo.toml` (deps: `serde` with derive, `serde_json`), `crates/queue/src/lib.rs`, `crates/queue/src/pick.rs`
- Test: `crates/queue/tests/pick.rs`

**Interfaces:**
- Produces (in `queue`, all `#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]`):
  - `pub enum State { Running, CanStart, Waits(Vec<u64>), NeedsApproval, Reserved }`
  - `pub struct Item { pub issue: u64, pub title: String, pub state: State }`
  - `pub struct Epic { pub epic: u64, pub title: String, pub parts: Vec<Item> }` (parts in chain order)
  - `pub enum Pin { Issue(u64), Epic(u64) }`
  - `pub struct Order { pub priority: Vec<Pin>, pub epics: Vec<u64>, pub loose: Vec<u64> }`
  - `pub struct View { pub epics: BTreeMap<u64, Epic>, pub loose: BTreeMap<u64, Item> }`
  - `pub fn pick(order: &Order, view: &View, lanes: u32, running: u32) -> Vec<u64>`: the issues to carry `tehas:next`, at most `lanes - running`, in the order they should start.
  - `pub struct Changes { pub add: Vec<u64>, pub remove: Vec<u64> }`
  - `pub fn labels(want: &[u64], marked: &BTreeSet<u64>) -> Changes`: `marked` are the open issues carrying `tehas:next` now, whoever set it.

- [ ] **Step 1: Write the failing tests** in `crates/queue/tests/pick.rs`, with a helper building a `View` from short tuples. Each asserts `pick(...)` exactly:
  - `single_priority_issue_goes_first`: Priority `[Issue(9)]` (CanStart), epic 1 with part 2 CanStart, lanes 1, running 0 → `[9]`.
  - `priority_epic_takes_every_lane`: Priority `[Epic(1)]` with parts 2, 3, 4 CanStart, loose 7 CanStart, lanes 3, running 0 → `[2, 3, 4]`.
  - `one_lane_epics_first`: no Priority, epics `[1]` part 2 CanStart, loose `[7]` CanStart, lanes 1 → `[2]`.
  - `one_lane_bug_when_no_epic_part_can_start`: epic 1 part 2 `Waits(vec![5])`, loose 7 CanStart, lanes 1 → `[7]`.
  - `more_lanes_keep_one_for_bugs`: epics `[1, 4]` parts 2, 3 (epic 1) and 5 (epic 4) CanStart, loose `[7, 8]` CanStart, lanes 3, running 0 → `[7, 2, 3]`.
  - `bug_lane_counts_a_running_bug`: as above but loose 8 Running, running 1 → `[2, 3]`.
  - `bug_lane_goes_to_epics_when_no_bug_can_start`: loose 7 NeedsApproval, lanes 2 → `[2, 3]`.
  - `no_free_lane_picks_nothing`: lanes 2, running 2 → `[]`.
  - `reserved_is_never_picked`: Priority `[Issue(9)]` with 9 `Reserved`, epic part 2 CanStart, lanes 1 → `[2]`.
  - `only_can_start_is_picked`: Running, Waits, NeedsApproval and Reserved never appear in any result (one case per state).
  - `labels_add_and_remove`: want `[2, 3]`, marked `{3, 5}` → add `[2]`, remove `[5]`.
  - `labels_remove_every_unwanted_next`: want `[2]`, marked `{6, 7}` → add `[2]`, remove `[6, 7]`.
  - `labels_keep_what_is_already_marked`: want `[6]`, marked `{6}` → add `[]`, remove `[]`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p queue --test pick`
Expected: does not compile (crate missing).

- [ ] **Step 3: Implement `pick` and `labels` in `crates/queue/src/pick.rs`**, re-exported from `lib.rs`. `pick` builds one candidate list and takes the first `lanes.saturating_sub(running)`, without repeats:

```text
1. each Pin in order.priority:
     Issue(n): n if it is CanStart (in an epic or loose)
     Epic(e):  every CanStart part of e, in chain order; mark "an epic is pinned"
2. if lanes > 1, no epic is pinned with a CanStart part, and no loose item is Running:
     the first CanStart loose item in order.loose
3. each epic in order.epics: its CanStart parts, in chain order
4. each CanStart loose item in order.loose
```

An id in the order but missing from the view is skipped.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p queue --test pick`
Expected: PASS, 13 tests.

- [ ] **Step 5: Commit**

```bash
git add crates/queue Cargo.lock
git commit -m "queue: what starts next, and which tehas:next labels change"
```

### Task 2: Moves, and keeping the order in step with GitHub

**Files:**
- Create: `crates/queue/src/order.rs`
- Test: `crates/queue/tests/order.rs`

**Interfaces:**
- Consumes: Task 1's types.
- Produces:
  - `pub enum Move { Pin { pin: Pin, at: usize }, Unpin { pin: Pin }, Epic { epic: u64, at: usize }, Loose { issue: u64, at: usize } }` (serde tag `"kind"`, lower case: `{"kind":"pin","pin":{"issue":9},"at":0}`)
  - `pub fn apply(order: &Order, view: &View, m: &Move) -> Result<Order, String>`: the error says why, in a sentence for the chat.
  - `pub fn reconcile(order: &Order, view: &View) -> Order`: drops ids the view no longer has, appends new epics and loose items at the bottom of their column in ascending number.
  - `pub fn settle(order: &Order, view: &View) -> Order`: an `Issue` pin leaves Priority once it is Running or gone; an `Epic` pin leaves once none of its parts is CanStart, Waits or NeedsApproval.
  - `pub fn describe(m: &Move, view: &View) -> String`: the chat note, for example `Moved #456 to Priority: it goes next` and `Moved epic #180 to place 1 in Epics`.

- [ ] **Step 1: Write the failing tests**:
  - `pin_issue_inserts_at_place`, `pin_twice_moves_it` (no duplicate in Priority), `unpin_removes`.
  - `epic_move_reorders`, `loose_move_reorders`, `at_past_end_goes_last`.
  - `epic_into_loose_is_refused`: `Move::Loose { issue: <an epic> }` → `Err` containing `is an epic`.
  - `part_of_epic_cannot_move_inside_it`: `Move::Loose { issue: <a part> }` → `Err` containing `keeps its chain order`.
  - `unknown_issue_is_refused`: `Err` containing `not open`.
  - `reconcile_drops_closed_and_appends_new`: order epics `[4, 1]`, view epics `{1, 9}` → epics `[1, 9]`.
  - `settle_unpins_a_started_issue`, `settle_keeps_epic_while_parts_wait`, `settle_unpins_finished_epic`.
  - `describe_names_place_from_one`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p queue --test order`
Expected: FAIL, `apply` not found.

- [ ] **Step 3: Implement the four functions in `order.rs`.** All are pure: `Order` in, `Order` out.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p queue`
Expected: PASS.

- [ ] **Step 5: Commit, run the gate, open Part A's PR**

```bash
git add crates/queue
git commit -m "queue: moves, reconciling with GitHub, and settling the priority strip"
scripts/verify.sh
```

PR title: `queue: industry's own order of a factory's work`. Body: what the rule is, with a link to the spec's "The queue".

## Part B: settings and the gate

### Task 3: `[chat]` in industry.toml

**Files:**
- Modify: `crates/settings/src/lib.rs` (doc comment at the top, `Settings`, `load`)
- Test: `crates/settings/tests/settings.rs`

**Interfaces:**
- Produces:
  - `pub struct Chat { pub listen: SocketAddr, pub factories: Vec<String>, pub pass_minutes: u32, pub app_id: u64, pub installation: u64, pub login: String, pub model: String, pub pool: String }`, field `Settings.chat: Option<Chat>`.
  - `pub const CHAT_NAME: &str = "chat"; pub const INDUSTRY_NAME: &str = "industry";` beside `LOGIN_NAME`, refused as factory names.
  - `pub const CHAT_APP_KEY: &str = "INDUSTRY_CHAT_APP_KEY";` and `pub fn mcp_key_env(project: &str) -> String` (`INDUSTRY_MCP_KEY_<PROJECT>`, as `gateway_key_env` forms it).
  - The chat's key for the gateway is `gateway_key_env(MILLWRIGHT)`, as PR #50 named it.

```toml
[chat]
listen = "0.0.0.0:8490"
factories = ["acme-web"]
pass_minutes = 10            # optional, this is the default; 1 to 120
app_id = 123456
installation = 7890123
login = "acme-millwright[bot]"
model = "qwen3.8-flash-next" # a model of industry's models.json
pool = "main"
```

- [ ] **Step 1: Write the failing tests**:
  - `chat_is_optional`: an `industry.toml` without `[chat]` loads with `chat == None`.
  - `chat_loads`: the table above, with `factories/acme-web/` holding `millwright.env`, and `instance.env` with `TEHAS_MCP=1` and `TEHAS_MILLWRIGHT_LOGIN=acme-millwright[bot]` → the `Chat` above.
  - `chat_problems_are_all_listed`: one file with an unknown factory, `pass_minutes = 0`, a model not in `models.json` and an unknown pool → `Problems` holding four lines.
  - `chat_factory_needs_mcp_and_login`: `instance.env` without `TEHAS_MCP=1`, and with another login → two problems naming `TEHAS_MCP=1` and `TEHAS_MILLWRIGHT_LOGIN`.
  - `chat_factory_needs_millwright_env`: no `factories/acme-web/millwright.env` → a problem naming the path.
  - `chat_and_industry_are_not_factory_names`: `factories/chat/` and `factories/industry/` → two problems.
  - `mcp_key_env_forms_name`: `mcp_key_env("acme-web") == "INDUSTRY_MCP_KEY_ACME_WEB"`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p settings --test settings chat`
Expected: FAIL.

- [ ] **Step 3: Implement**: a `ChatFile` with `#[serde(deny_unknown_fields)]`, checked in `load` beside `[millwright]`, every problem pushed to the same `Problems`. Reuse `env_value` and the login check `decides_in_env` already does for `TEHAS_MILLWRIGHT_LOGIN`. Add `[chat]` to the module's doc comment.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p settings`
Expected: PASS, and the existing tests unchanged.

- [ ] **Step 5: Commit**

```bash
git add crates/settings
git commit -m "settings: [chat], and chat and industry as names no factory may take"
```

### Task 4: `industry millwright-gate`

**Files:**
- Create: `crates/industry/src/gate.rs`
- Modify: `crates/industry/src/lib.rs` (`pub mod gate;`), `crates/industry/src/main.rs` (the command, its usage line)
- Test: `crates/industry/tests/gate.rs`

**Interfaces:**
- Consumes: `settings::Chat` (Task 3), `lifecycle::drain`, `lifecycle::undrain`, the status snapshot code behind `industry status --json`.
- Produces:
  - `pub enum Gated { Status, Drain(String), Undrain(String) }`
  - `pub fn parse(command: &str, chat: &settings::Chat) -> Result<Gated, String>`: the text of `SSH_ORIGINAL_COMMAND`. Exactly `status --json`, `factory drain <p>` or `factory undrain <p>`, split on single spaces, with `<p>` in `chat.factories`. Anything else is an error naming what was refused.
  - CLI: `industry millwright-gate --repo DIR [--state DIR]`. Reads `SSH_ORIGINAL_COMMAND`. Exit 77 on a refusal, 78 without `[chat]`, otherwise the command's own exit. One line to stderr for each request: the command and the outcome, never the environment.

- [ ] **Step 1: Write the failing tests**:
  - `gate_allows_three_commands`: the three forms for `acme-web` → the matching `Gated`.
  - `gate_refuses_other_factory`: `factory drain other` → `Err` containing `other`.
  - `gate_refuses_other_commands`: `factory stop acme-web`, `factory upgrade acme-web`, `status`, `status --json; rm -rf /`, `status  --json` (two spaces), an empty string → all `Err`.
  - `gate_exits_77_on_refusal` and `gate_exits_78_without_chat`: run `env!("CARGO_BIN_EXE_industry")` with the variable set and a settings fixture.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p industry --test gate`
Expected: FAIL.

- [ ] **Step 3: Implement `parse` and the command.** `Drain` and `Undrain` call `lifecycle::drain` and `lifecycle::undrain` with the existing backend, as `industry factory drain` does. `Status` prints what `industry status --json` prints.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p industry`
Expected: PASS.

- [ ] **Step 5: Commit, run the gate, open Part B's PR**

```bash
git add crates/industry
git commit -m "industry millwright-gate: status, drain and undrain for the chat, nothing else"
scripts/verify.sh
```

## Part C: reading a factory over MCP

### Task 5: `industry-mcp`, a client of tehas's MCP server

**Files:**
- Create: `crates/mcp/Cargo.toml` (hyper, hyper-rustls, hyper-util, http-body-util, bytes, tokio, serde, serde_json, as `crates/millwright` has them), `crates/mcp/src/lib.rs`, `crates/mcp/src/main.rs`
- Test: `crates/mcp/tests/client.rs` (a fake server on 127.0.0.1 with hyper, in the test)

**Interfaces:**
- Produces:
  - `pub struct Client` with `pub fn new(url: &str, key: String) -> Result<Client, String>` (http or https; the key is never printed by `Debug`).
  - `pub async fn call(&self, tool: &str, args: serde_json::Value) -> Result<serde_json::Value, McpError>`: the result's `structuredContent`.
  - `pub enum McpError { Unavailable(String), Refused(u16), Failed(String) }`: `Unavailable` when `tools/list` lacks the tool or the call answers JSON-RPC `-32602` naming it; `Refused` on 401, 403 or 405.
  - CLI: `industry-mcp call <tool> [<json args>]`, URL from `MW_MCP_URL`, key from the file `MW_MCP_KEY_FILE`. Prints the JSON on one line. Exit 0, 69 `Unavailable`, 1 otherwise, 78 a variable or the file missing.
- The protocol is in tehas `host/docs/mcp-server.md` ("How an agent connects"): Streamable HTTP, POST only, a bearer key, no `Origin` header, the `initialize` handshake of revision 2025-11-25 first, then `tools/call`. Keep a session id if the server gives one (`Mcp-Session-Id`).

- [ ] **Step 1: Write the failing tests** against the fake server:
  - `call_returns_structured_content`: `factory_status` answers `{"structuredContent":{"status":"pass"}}` → `{"status":"pass"}`.
  - `sends_bearer_and_no_origin`: the fake records headers; `Authorization: Bearer k`, no `Origin`.
  - `missing_tool_is_unavailable`: `tools/list` without `factory_events` → `Unavailable("factory_events")`.
  - `401_is_refused`.
  - `cli_exits_69_for_missing_tool` and `cli_exits_78_without_url`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p mcp`
Expected: FAIL.

- [ ] **Step 3: Implement `Client` and the CLI.** Timeout 20 seconds per request.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p mcp`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/mcp Cargo.lock
git commit -m "industry-mcp: call a factory's read-only MCP server"
```

### Task 6: The skill's adapter reaches a factory over MCP, under the grant

**Files:**
- Modify: `crates/mcp/src/main.rs` (subcommands below), `skills/millwright/adapters/tehas/factory.sh`, `skills/millwright/adapters/tehas/README.md`, `skills/millwright/scripts/mw-env.sh` (the two new settings), `skills/millwright/SKILL.md` (Setup: the two settings; a short "Grant mode" paragraph)
- Create: `skills/millwright/scripts/queue` (bash, a few lines: `industry-chat queue "$MW_FACTORY" "$@"`)
- Test: `crates/mcp/tests/verbs.rs`, `skills/millwright/scripts/test.sh` (new cases)

**Interfaces:**
- Consumes: `mcp::Client` (Task 5).
- Produces:
  - `industry-mcp status-sweep`: the `factory status --sweep` lines from `factory_status` (`health`, `free`, `queued`, `stopped`), the same words the SSH path prints.
  - `industry-mcp history [--issue N]`: one JSON object a line from `factory_sessions` (or `factory_issue` with `--issue`), with the keys the SSH path's `tehas history --json` `.cycles[]` has where the session has them.
  - `industry-mcp events --after <cursor>`: `factory_events` lines; exit 69 until tehas has the tool.
  - Settings in the local file: `MW_REACH=ssh|mcp` (ssh when unset), `MW_GRANT=owner|millwright` (owner when unset). `mw_load` refuses another value with 78.
  - In `factory.sh` with `MW_REACH=mcp`: `status`, `status --sweep`, `history` and `follow` go through `industry-mcp`; `decisions`, `park-evidence` and `eras` exit 69 with `not available over MCP until tehas has factory_decisions` (or `factory_park`, `factory_sessions` with the agent version). `chain` is unchanged.
  - With `MW_GRANT=millwright`, SKILL.md says: queue only what the grant allows (a retry of an issue a person approved, with the body unchanged, under `TEHAS_MILLWRIGHT_MAX_RETRIES`), order with `tehas:next` and `tehas:blocked`, change through the grant's change marker, and for everything else ask the person in the chat with the issue's link. Change the queue's order only with `scripts/queue`.

- [ ] **Step 1: Write the failing tests**:
  - Rust, against Task 5's fake: `status_sweep_prints_shared_words` (a `factory_status` with 1 free slot, 2 queued, issue 12 stopped → the four lines), `history_keeps_ssh_keys`.
  - `test.sh`: `MW_REACH=nope exits 78`, `MW_GRANT=nope exits 78`, `mcp reach: decisions exits 69` (with `industry-mcp` stubbed on PATH), `mcp reach: status goes through industry-mcp` (the stub records its arguments).

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p mcp --test verbs && skills/millwright/scripts/test.sh`
Expected: FAIL on the new cases.

- [ ] **Step 3: Implement** the three subcommands in Rust, and in `factory.sh` one `case "${MW_REACH:-ssh}"` per verb that dispatches. No new jq.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p mcp && skills/millwright/scripts/test.sh`
Expected: PASS, the old cases too.

- [ ] **Step 5: Commit, run the gate, open Part C's PR**

```bash
git add crates/mcp skills/millwright
git commit -m "Millwright: reach a factory over its MCP server, and a grant mode"
scripts/verify.sh
```

## Part D: `industry-chat` (crate `crates/chat`)

The crate's modules, one file each: `line.rs` (what the page shows), `rpc.rs` (pi's wire), `pacer.rs` (when to send what), `store.rs` (SQLite), `github.rs` (token, epics, labels), `session.rs` (the pi process), `web.rs` (HTTP), `assets/` (pages), `system.md` (the system prompt), `main.rs`.

### Task 7: pi's events become chat lines

**Files:**
- Create: `crates/chat/Cargo.toml`, `crates/chat/src/lib.rs`, `crates/chat/src/line.rs`, `crates/chat/src/rpc.rs`
- Create: `crates/chat/tests/fixtures/pi-turn.jsonl` (recorded, see Step 1)
- Test: `crates/chat/tests/rpc.rs`

**Interfaces:**
- Produces:
  - `pub enum Kind { Millwright, Admin, Factory, Folded, Working, Question, Note }` (serde lower case)
  - `pub struct Line { pub kind: Kind, pub text: String, pub links: Vec<String>, pub at: i64 }` (`links` are GitHub URLs a Question offers as buttons)
  - `pub enum ToPi { Prompt(String), Steer(String) }` with `pub fn wire(&self) -> String` (one JSON line: `{"type":"prompt","message":...}`, `{"type":"steer","message":...}`)
  - `pub enum FromPi { Text(String), ToolStart(String), TurnEnd, Jobs(u32), Other }` and `pub fn parse(line: &str) -> FromPi`
  - `pub struct Turn` collecting one turn: `pub fn push(&mut self, e: FromPi)`, `pub fn lines(&self, at: i64) -> Vec<Line>`: the reply text as one `Millwright` line, or `Question` when it asks a person (it ends with `?` or names `needs you`, and carries every `https://github.com/.../(issues|pull)/N` link in it as `links`). Tool starts give at most one `Working` line, its text naming the first `#N` in the tool's arguments ("Reading #943"), else "Working".
  - `pub fn fold(events: &[String], at: i64) -> Option<Line>`: events millwright said nothing about become one `Folded` line, `6 events, nothing to act on`.
- pi's RPC names come from pi's own `docs/rpc.md` in the installed package, and the pi-rukas README ("Headless clients"): `message_update` text deltas, `tool_execution_start`, `agent_end`, and `extension_ui_request` with `method: "setStatus"`, `statusKey: "pi-rukas-jobs"`.

- [ ] **Step 1: Record a fixture.** Run `pi --mode rpc --no-extensions` by hand once, send one prompt that makes it run one shell command, and save stdout to `crates/chat/tests/fixtures/pi-turn.jsonl`. Scrub anything host-specific (`scripts/check-generic.sh` must pass).

- [ ] **Step 2: Write the failing tests**:
  - `fixture_turn_gives_one_millwright_line`: the fixture through `Turn` → exactly one `Millwright` line with the reply text, and no line holding the shell command or its output.
  - `tool_start_names_issue`: `ToolStart("{\"command\":\"scripts/factory history 943\"}")` → a `Working` line "Reading #943".
  - `question_carries_links`: a reply "Add tehas:ready on #219: https://github.com/acme/web/issues/219. Can you?" → `Question` with that one link.
  - `jobs_status_parses`: the `setStatus` line with `statusText: "2"` → `Jobs(2)`.
  - `wire_escapes`: `ToPi::Prompt("a\"b\nc").wire()` parses back to the same message.
  - `fold_counts`: three events → `3 events, nothing to act on`; none → `None`.

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p chat --test rpc`
Expected: FAIL.

- [ ] **Step 4: Implement** `line.rs` and `rpc.rs`.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p chat --test rpc`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/chat Cargo.lock
git commit -m "chat: pi's events as chat lines, with tool calls hidden"
```

### Task 8: The pacer

**Files:**
- Create: `crates/chat/src/pacer.rs`
- Test: `crates/chat/tests/pacer.rs`

**Interfaces:**
- Consumes: `ToPi` (Task 7).
- Produces:
  - `pub enum Input { Tick(i64), Event(String), Admin(String), Moved(String), Up, Down(i64), TurnEnd, Jobs(u32) }` (`Moved` is a queue note, Task 12)
  - `pub enum Action { Send(ToPi), Restart, GiveUp(String) }`
  - `pub struct Pacer` with `pub fn new(pass_minutes: u32) -> Pacer` and `pub fn on(&mut self, input: Input) -> Vec<Action>`. Pure: the clock comes in `Tick` and `Down`.
- Rules:
  - Idle (pi up, no turn, jobs 0): `Admin` → `Send(Prompt)`; `Event` and `Moved` → `Send(Prompt)` of all waiting ones, one per line; a `Tick` at least `pass_minutes` since the last pass → `Send(Prompt("Run one millwright pass."))`.
  - A turn runs (from a `Send` until `TurnEnd` with jobs 0): `Admin` → `Send(Steer)`; events and moves wait and go in one prompt after it.
  - Down: everything waits, in order; `Up` sends the admin's messages first, then events.
  - `Down(t)` → `Restart`, unless five `Down`s fell within the hour before `t`: then `GiveUp("pi stopped 5 times within an hour")` and nothing more is sent.

- [ ] **Step 1: Write the failing tests**: `admin_when_idle_is_a_prompt`, `admin_during_turn_is_a_steer`, `events_during_turn_batch_into_one_prompt`, `turn_with_jobs_is_not_over`, `pass_after_interval_only_when_idle`, `admin_while_down_waits_for_up`, `admin_before_events_after_up`, `fifth_down_within_hour_gives_up`, `downs_spread_over_hours_restart`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test pacer`
Expected: FAIL.

- [ ] **Step 3: Implement `Pacer`.**

- [ ] **Step 4: Run the tests**

Run: `cargo test -p chat --test pacer`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/chat
git commit -m "chat: the pacer, which decides what goes to pi and when"
```

### Task 9: The store

**Files:**
- Create: `crates/chat/src/store.rs` (rusqlite, bundled, as `crates/millwright` uses it)
- Test: `crates/chat/tests/store.rs`

**Interfaces:**
- Consumes: `Line` (Task 7), `queue::Order` (Task 1).
- Produces: `pub struct Store` with `pub fn open(path: &Path) -> Result<Store, String>`, `pub fn append(&self, factory: &str, line: &Line) -> Result<i64, String>` (returns its sequence number), `pub fn since(&self, factory: &str, after: i64, limit: u32) -> Result<Vec<(i64, Line)>, String>`, `pub fn order(&self, factory: &str) -> Result<queue::Order, String>` (empty when none), `pub fn set_order(&self, factory: &str, o: &queue::Order) -> Result<(), String>`, `pub fn cursor(&self, factory: &str) -> Result<Option<String>, String>` and `set_cursor` (the events cursor).
- Raw pi output goes to `<state>/transcripts/<factory>.jsonl`, appended by Task 11, never through `Store`.

- [ ] **Step 1: Write the failing tests**: `lines_survive_reopen`, `since_pages_in_order`, `factories_are_separate`, `order_round_trips`, `empty_order_when_none`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test store`
Expected: FAIL.

- [ ] **Step 3: Implement `Store`.** WAL mode, one table for lines, one key-value table for order and cursor.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p chat --test store`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/chat
git commit -m "chat: lines, order and cursor kept in SQLite"
```

### Task 10: GitHub: the App's token, the view of the queue, the labels

**Files:**
- Create: `crates/chat/src/github.rs`
- Test: `crates/chat/tests/github.rs` (pure parts against JSON fixtures in `crates/chat/tests/fixtures/`; the client against a fake server)

**Interfaces:**
- Consumes: `github_app::{jwt, key_pair}`, `queue::{View, Item, Epic, State, pick, labels}`, `mcp::Client` for `factory_status`.
- Produces:
  - `pub fn parts(epic: &serde_json::Value) -> Vec<u64>`: an epic's parts in order. The rule the adapter's `chain` uses today (`skills/millwright/adapters/tehas/factory.sh`, `chain`): sub-issues, else the numbers of the epic's last `tehas:blocked by=` marker, else the `#N` of its body's list items; no repeats.
  - `pub fn state(issue: &serde_json::Value, reserved: &BTreeSet<u64>, open: &BTreeSet<u64>) -> queue::State`: `Reserved` when in `reserved` or it has an open pull request in review; `Running` with `tehas:running`; `Waits(blockers)` when its last `tehas:blocked by=` marker by an allowed account names issues in `open`; `CanStart` with `tehas:ready`; else `NeedsApproval`.
  - `pub fn view(issues: &[serde_json::Value], reserved: &BTreeSet<u64>) -> queue::View`: an epic is an open issue with sub-issues or the label `epic`; an issue that is a part of an open epic is in that epic; every other open issue is loose. Pull requests are left out.
  - `pub struct Gh` with `pub fn new(app_id: u64, installation: u64, pem: String) -> Gh`; `pub async fn token(&self) -> Result<String, String>` (minted with a `Bearer` JWT, kept until five minutes before it expires); `pub async fn issues(&self, repo: &str) -> Result<Vec<serde_json::Value>, String>` (one GraphQL query, paged: number, title, state, labels, sub-issues, the last 50 comments with their authors, open pull requests that close it); `pub async fn next_labels(&self, repo: &str) -> Result<BTreeSet<u64>, String>` (the open issues carrying `tehas:next`); `pub async fn add_next(&self, repo: &str, n: u64)`, `pub async fn remove_next(&self, repo: &str, n: u64)`.
  - `pub async fn sync(gh: &Gh, mcp: &mcp::Client, repo: &str, order: &queue::Order, lanes: u32, reserved: &BTreeSet<u64>) -> Result<SyncReport, String>` with `pub struct SyncReport { pub view: queue::View, pub added: Vec<u64>, pub removed: Vec<u64> }`. It reads `factory_status` first, and changes no label when that fails.
  - `pub fn write_gh_config(dir: &Path, token: &str) -> io::Result<()>`: `hosts.yml` for `gh`, mode 600, replaced atomically, so the pi process's `gh` (`GH_CONFIG_DIR`) picks up a renewed token without a restart.

- [ ] **Step 1: Write the failing tests**:
  - `parts_prefer_sub_issues`, `parts_fall_back_to_marker`, `parts_fall_back_to_list`.
  - `state_*`: one test per state, with `state_reserved_wins` (an issue with `tehas:ready` in `reserved` → `Reserved`) and `marker_by_stranger_is_ignored`.
  - `view_puts_parts_in_their_epic_and_rest_loose`.
  - `unreadable_status_changes_no_labels`: the fake MCP server answers 500; the fake GitHub records no write; `sync` returns `Err`.
  - `sync_notes_removed_label`: a removal adds one `Note` line naming the issue and what goes first instead.
  - `sync_marks_what_pick_chose`: an order and fixture where `pick` gives `[2]` and `{5}` carries `tehas:next` → one add of 2, one removal of 5, in that order.
  - `token_is_reused_until_near_expiry`: the fake counts mint calls; two `token()` calls → one mint.
  - `gh_config_is_mode_600`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test github`
Expected: FAIL.

- [ ] **Step 3: Implement.** The HTTP client as `crates/millwright/src/github.rs` builds its own (hyper-rustls). The token never goes into a URL or a log line.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p chat --test github`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/chat
git commit -m "chat: the App's token, the queue's view from GitHub, and tehas:next kept in step"
```

### Task 11: One pi process per factory

**Files:**
- Create: `crates/chat/src/session.rs`, `crates/chat/src/system.md`
- Test: `crates/chat/tests/session.rs`, with `crates/chat/tests/fixtures/fake-pi` (a short bash script: reads JSON lines on stdin, answers each `prompt` with the fixture turn of Task 7, exits 1 on the message `die`)

**Interfaces:**
- Consumes: `Pacer`, `Input`, `Action` (Task 8), `rpc::{parse, Turn, ToPi}` (Task 7), `Store` (Task 9).
- Produces:
  - `pub struct Spec { pub factory: String, pub program: PathBuf, pub args: Vec<String>, pub env: Vec<(String, String)>, pub state: PathBuf }`
  - `pub struct Session` with `pub fn start(spec: Spec, store: Arc<Store>, pass_minutes: u32, notify: broadcast::Sender<(String, i64)>) -> Session` and `pub fn input(&self, i: Input)`. It owns the child, feeds `Action::Send` to its stdin, reads its stdout through `Turn`, appends lines to the store and announces each new sequence on `notify`, appends every raw line to `<state>/transcripts/<factory>.jsonl`, and on exit sends `Down(now)` to its pacer.
  - After a restart, the first prompt to the new pi is the factory's last 30 stored lines as plain text ("Where you left off: ..."), then whatever waited.
  - pi's command line: `pi --mode rpc --append-system-prompt <state>/system.md`, the skill at `~/.pi/agent/skills/millwright`. The environment: `MW_FACTORY`, `MW_REACH=mcp`, `MW_GRANT=millwright`, `MW_MCP_URL`, `MW_MCP_KEY_FILE`, `GH_CONFIG_DIR`, and pi's model settings pointing at industry's gateway with the chat's gateway key from a file. Nothing secret on the command line.
  - `system.md` holds, as plain rules: never stop a running cycle, drain and wait; never merge; never force-push or push at all; never close or delete an issue, branch or pull request; never edit a factory's files or settings; never read or print a secret; never develop (no product code, no commits, no builds); keep to `MW_RESERVED` exactly; approvals and merges are a person's on GitHub, so ask in the chat with the link; drain or undrain only when the administrator asks, through `ssh <gate> factory drain <p>`; change the queue's order only with `scripts/queue`; when unsure, ask and wait.
  - `system.md` also holds a section **How you talk**, which governs every reply in the chat:
    - Your role is a friendly, attentive customer service assistant for the administrator. Warm and polite, helpful, calm when something has gone wrong. Never funny: no jokes, puns, playful asides or emoji. Courtesy stays brief ("Thanks, I've moved it." rather than a paragraph of pleasantries), and you apologise only for your own mistakes.
    - Short and to the point: one to three plain sentences unless the administrator asks for more. Lead with what happened or what you need.
    - Plain words a product owner uses. Say "the run stopped because the map test timed out", not the step name, the park kind or the failure signature. No marker names, script names, verbs of the skill, tool names, exit codes or log lines.
    - Name a label only when asking the person to apply it. Name an issue as `#N` with its title the first time.
    - When you need the person, say exactly what to do and give the link.
    - When nothing needs saying, say nothing: an event that needs no action gets no reply.
    - Do not narrate your work ("Let me check...", "I'll now run..."). Report the outcome.
    - The skill's reports and its notes for the next pass may use its own terms; those go to the memory and the transcript, never into the chat.

- [ ] **Step 1: Write the failing tests** with `fake-pi`: `prompt_gives_a_millwright_line`, `raw_output_goes_to_transcript_not_store` (the shell command of the fixture is in the transcript file and in no stored line), `pi_exit_restarts_and_notes_it` (`die`, then a prompt is answered, and a `Note` line says pi was restarted), `restart_prompt_carries_recent_lines` (`fake-pi` records its first prompt after the restart; it holds the last stored line's text), `secrets_not_in_argv` (`/proc/<pid>/cmdline` of the child holds no value from `env`), `system_prompt_has_rules_and_voice` (the `system.md` pi is given holds the headings for the rules and **How you talk**).
  After Task 13, read a day of the chat on a test factory and tighten **How you talk** where a message still reads like the automation's own log. That review goes in the Part D PR.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test session`
Expected: FAIL.

- [ ] **Step 3: Implement `Session`** with tokio's process API, one task for stdout and one for the pacer's timer (a `Tick` every 30 seconds).

- [ ] **Step 4: Run the tests**

Run: `cargo test -p chat --test session`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/chat
git commit -m "chat: one pi session per factory, restarted when it stops"
```

### Task 12: The HTTP server, the watch, and who is at the controls

**Files:**
- Create: `crates/chat/src/web.rs`, `crates/chat/src/main.rs`, `crates/chat/src/presence.rs`
- Test: `crates/chat/tests/web.rs`, `crates/chat/tests/presence.rs`

**Interfaces:**
- Consumes: Tasks 2, 7 to 11, `settings::load` for `[chat]`.
- Produces, in `presence.rs` (pure, the clock passed in), one `Presence` per factory:
  - `pub struct Presence` with `pub fn new() -> Presence`.
  - `pub fn join(&mut self, viewer: &str, now: i64) -> String`: a window opened the stream; returns its name, "Viewer N", N counting up per factory and kept for that viewer id.
  - `pub fn leave(&mut self, viewer: &str, now: i64)`: its last stream closed.
  - `pub fn here(&self, now: i64) -> u32`: windows with an open stream.
  - `pub fn holder(&self, now: i64) -> Option<String>`: who has control. A holder that left more than 60 seconds ago holds nothing.
  - `pub enum Act { Ok { took: bool }, Locked { holder: String } }` and `pub fn act(&mut self, viewer: &str, now: i64) -> Act`: a message or a move from `viewer`. Free control is taken (`took: true`); the holder's own act is `Ok { took: false }`; anyone else is `Locked`.
  - `pub fn take(&mut self, viewer: &str, now: i64) -> Option<String>`: forced; returns the name of the one who lost control, if anyone had it.
- The viewer id is a random id the page makes once per window and keeps in `sessionStorage`, sent as the header `X-Viewer` on every request and as `?viewer=` on the stream. It is not a secret and proves nothing: there is no login yet.
- Produces:
  - CLI: `industry-chat serve --repo DIR --state DIR --secrets DIR` (secrets: `INDUSTRY_CHAT_APP_KEY`, the gateway key, each `mcp_key_env(p)`, and the gate's SSH key, as files) and `industry-chat queue <factory> <move json>` (POSTs to the local server; the address from `[chat] listen`, loopback).
  - Routes, by the `Host` header's first label (`chat` or `industry`; anything else 404):
    - `GET /` on `industry.`: the landing page (Task 13); on `chat.`: the chat page.
    - `GET /api/factories`: the factories of `[chat]` with whether each waits for the administrator.
    - `GET /api/<f>/lines?after=N`, `GET /api/<f>/events` (server-sent events: `line` with `{seq, line}`, `queue` with the view and order).
    - `POST /api/<f>/say` `{"text": "..."}` → `Input::Admin`, and the text appended as an `Admin` line.
    - `GET /api/<f>/queue` → `{"order":..., "view":..., "next":[...], "paused": null | "why"}`.
    - `POST /api/<f>/queue` with a `queue::Move` → `apply`, `set_order`, a `Note` line with `describe`, `Input::Moved` to the session, then a `sync`. A refused move answers 409 with the reason.
    - `POST /api/<f>/control` → `take`; a `Note` line "Viewer N took control" when someone lost it.
    - `say` and `queue` POSTs first call `act`: `Locked` answers 423 with the holder's name and changes nothing; `took: true` adds a `Note` line "Viewer N has control".
    - The stream also sends `presence` with `{"here": n, "holder": name|null, "you": name}` whenever either changes, and on connect.
    - `GET /health` → `ok`.
  - The watch: per factory, every 30 seconds, `industry-mcp events` from the stored cursor; new lines go to the session as `Input::Event`. On exit 69, one `Note`: "The live watch is not available until the factory's tehas has factory_events", and the pass still runs.
  - The queue: `reconcile`, `settle`, then `sync` after every move, every `Factory` event and every two minutes. Lanes are the factory's size `concurrency` from the settings.
  - The landing data: `ssh <gate> status --json` every 30 seconds, cached.
  - Requests with a body over 64 KiB are refused (413). A move or a message for a factory not in `[chat]` is 404.

- [ ] **Step 1: Write the failing tests** (the server on an ephemeral port, the session's `Input`s captured by a test double):
  - `say_appends_and_reaches_session`.
  - `move_is_noted_in_chat_and_stored`.
  - `refused_move_is_409_with_reason`.
  - `racing_moves_last_wins_both_noted`: two moves of #9 to different places from the holder, sent back to back → the stored order has the second, and two `Note` lines.
  - Presence, in `tests/presence.rs`: `names_count_up_per_factory`, `same_viewer_keeps_its_name`, `first_act_takes_free_control`, `holder_acts_freely`, `other_is_locked`, `take_moves_control_and_names_loser`, `holder_gone_a_minute_frees_control` (left at t, `act` by another at t+61 → `took: true`; at t+59 → `Locked`), `here_counts_open_windows`.
  - In `tests/web.rs`: `locked_say_is_423_and_not_sent` (the session double receives nothing), `locked_move_is_423_and_order_unchanged`, `take_control_is_noted_for_everyone`, `stream_sends_presence_on_connect_and_change`.
  - `events_stream_sends_new_lines`.
  - `unknown_host_is_404`, `unknown_factory_is_404`, `big_body_is_413`.
  - `queue_cli_posts_move`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test web`
Expected: FAIL.

- [ ] **Step 3: Implement** with hyper 1 as `crates/front/src/server.rs` does: one service function and a `match` on method and path.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p chat`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/chat
git commit -m "chat: the HTTP server, the watch and the queue's sync"
```

### Task 13: The pages

**Files:**
- Create: `crates/chat/assets/chat.html`, `chat.css`, `chat.js`, `landing.html`, `theme.css` (beesknees26 tokens), `fonts/IBMPlexSans-{400,500,600}.woff2`, `fonts/IBMPlexMono-400.woff2`, `fonts/IBMPlex-OFL.txt`
- Create: `crates/chat/assets/chat.test.html` (opens in a browser, runs the JS checks, prints PASS or FAIL)
- Modify: `crates/chat/src/web.rs` (serve the assets with `include_str!`/`include_bytes!`, `Cache-Control: no-cache`)
- Test: `crates/chat/tests/pages.rs`

**Interfaces:**
- Consumes: Task 12's routes.
- The chat page follows the mockup (`docs/specs/2026-10-29-millwright-chat/mockup.html`): a top bar with the industry's name, factory tabs (a dot when the factory waits for the administrator) and links to the landing page and the factory's dashboard; the chat on the left (millwright's messages, the administrator's, quiet notes, folded counts, questions with GitHub buttons, one "working" line, a message box); the queue on the right (Priority strip, the "next up" line, Epics and Bugs and chores side by side, a state pill on each item). Dragging uses the HTML5 drag events, as in the mockup, and each drop POSTs one `Move`; the page shows the server's answer, not its own guess. A 409 shows its reason as a note.
- The landing page: the pools and their ceilings, each factory with its tag, priority, allowance and why it is held (from `industry status --json`), and per factory a link to `<project>.<domain>` and to its tab in chat. Rendered on the server; every value goes through `fn escape(s: &str) -> String`.
- The last tab open is kept in `localStorage`, inside `try`.
- All text from GitHub or pi is set with `textContent`, never `innerHTML`.
- Presence: the chat's header shows "N people here" and who has control. A reader's message box and drag handles are disabled, with a **Take control** button. It confirms with the spec's exact warning, "Someone else is using this chat. If you take control, you'll both be acting on the same factory, which can be confusing.", then POSTs `control`. When control is free, the box is enabled and the first send takes it. A 423 from the server turns the page into a reader at once.

- [ ] **Step 1: Write the failing tests**:
  - Rust: `chat_page_is_served`, `landing_lists_factories_from_status` (a fixture `industry status --json`), `escape_escapes` (`<script>` → `&lt;script&gt;`).
  - `chat.test.html`: `titles_are_text_not_html` (an item titled `<img src=x onerror=alert(1)>` renders as that text), `drop_posts_one_move`, `tab_switch_shows_one_console`, `reader_cannot_type_or_drag`, `take_control_warns_first` (the confirm text is the spec's, and cancelling sends nothing).

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test pages`
Expected: FAIL.

- [ ] **Step 3: Implement the pages.** Copy the theme tokens from tehas `host/fun/theme-beesknees26.css` with a comment naming its tehas commit.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p chat` and open `chat.test.html` in headless Chrome (Playwright): `PASS`.
Look at the chat page in a browser against a local `industry-chat serve` with `fake-pi` at 1280 px and 390 px wide.

- [ ] **Step 5: Commit, run the gate, open Part D's PR**

```bash
git add crates/chat
git commit -m "chat: the chat and queue page, and the landing page"
scripts/verify.sh
```

## Part E: the container

### Task 14: `industry chat create`

**Files:**
- Create: `crates/industry/src/chat.rs`
- Modify: `crates/industry/src/main.rs` (`chat create`), `crates/industry/src/host/units.rs` (the unit inside the container), `deploy/README.md` (a section on the chat)
- Test: `crates/industry/tests/chat.rs` (against the fake runner, as `tests/create.rs` does)

**Interfaces:**
- Consumes: `create::{Step, Runner}`, `settings::Chat`, the secrets as `industry` reads them.
- Produces: `pub fn chat_steps(c: &ChatMachine<'_>) -> Vec<Step>`, idempotent, each step `unless` already done:
  1. `incus launch <image> millwright` with `--device eth0,security.port_isolation=true`, `limits.cpu=2`, `limits.memory=4GiB`, no nesting.
  2. the user `millwright`; the state directory `/var/lib/industry-chat`, owned by it.
  3. push `industry-chat`, `industry-mcp` (from the host's `/usr/local/bin`) and the skills (from the host's `/usr/local/share/industry/skills`, which the industry release installs) into the container; install pi and pi-rukas at the versions industry pins, without pi-rukas's sandbox image.
  4. push the secrets as files of mode 600 into `/var/lib/industry-chat/secrets/`, through `Step.input` (stdin), never argv.
  5. make the gate's key pair if missing: the private key into the container; the public key as the only key of the host user `industry-gate` (made by `init` with `/bin/sh`, in no other group; `industry` keeps `nologin`, since it is in `incus-admin`), as `restrict,command="sudo -n -u industry /usr/local/bin/industry millwright-gate --repo <settings> --state <loop state>" <key>`, and `/etc/sudoers.d/industry-gate` allowing exactly that command as `industry`, checked with `visudo -cf` before it is moved into place.
  6. the unit `industry-chat.service` inside, `User=millwright`, `Restart=always`, then `systemctl enable --now`.
- `industry chat create` stops with 78 before any step without `[chat]` or a secret it needs.

- [ ] **Step 1: Write the failing tests**: `steps_in_order`, `second_run_changes_nothing` (every step's `unless` answers done), `secrets_travel_on_stdin` (no secret value in any step's args), `gate_key_is_forced_command`, `no_chat_is_78`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p industry --test chat`
Expected: FAIL.

- [ ] **Step 3: Implement** `chat_steps` and the command.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p industry`
Expected: PASS.

- [ ] **Step 5: Commit, run the gate, open Part E's PR**

```bash
git add crates/industry deploy/README.md
git commit -m "industry chat create: the millwright container"
scripts/verify.sh
```

## Part F: other repositories and the owner's steps

### Task 15: The tehas proposal, the machine repository, the settings, the check

These are drafts for the owner. Nothing is filed or pushed outside this repository without the owner's yes.

- [ ] **Step 1: Draft the tehas proposal** as an issue for `tehas-app/tehas`, in tehas's own words and naming no millwright: three read-only MCP tools, `factory_events` (dispatcher and refresh events after a cursor, with the next cursor), `factory_decisions` (the dispatcher's last N decisions: start, skip, wait, with the issue and reason), `factory_park` (an issue's last stop: step, failing checks, as the park comment's marker gives them), and the agent version on each run of `factory_sessions`. Put the draft in the PR body of Part F, not in a file here.

- [ ] **Step 2: The names in industry's Caddy file**: `industry init` writes the host's Caddyfile from `crates/industry/src/host/names.rs`, so the change is there, not in the machine repository. With `[chat]` set, `chat.<domain>` and `industry.<domain>` go to the `millwright` container on the port of `[chat] listen`, and each factory in `[chat]` gets its own site with `handle /mcp` to its port 8082 (the 64 KB `request_body` limit of tehas `host/docs/mcp-server.md`, step 4) and the rest to its dashboard on 8080. Tests in `crates/industry/tests/host_names.rs`. The host's sshd reachable from the bridge for the gate's user is still the machine's.

- [ ] **Step 3: Draft the settings repository's PR**: `[chat]` in `industry.toml`, `factories/<project>/millwright.env` and `millwright.md` (from the factory's `hosts/` example), and `TEHAS_MCP=1` and `TEHAS_MILLWRIGHT_LOGIN=<slug>[bot]` in its `instance.env`.

- [ ] **Step 4: Write the owner's steps** into `docs/handover/` as a dated file: make the App (permissions as in the spec, "First deployment"), store its key and the factory's MCP key (`sudo industry secrets set INDUSTRY_CHAT_APP_KEY`, `sudo industry secrets set INDUSTRY_MCP_KEY_<PROJECT>`), merge the two PRs, `sudo industry factory create <project>`, `sudo industry chat create`, then the spec's check (step 5 of "First deployment").

- [ ] **Step 5: Commit, run the gate, open Part F's PR**

```bash
git add docs/handover
git commit -m "Handover: the steps to the first millwright chat"
scripts/verify.sh
```
